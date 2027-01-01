"""Lays out the Windows live music models for the phone's own processor code.

The phone keeps the 8-bit weights of the Windows files as they are and only changes their
order, so that the processor reads each table once from front to back. Each file is a
`safetensors` file: a list of names and places, then the numbers.

`native/live_music_worker/src/phone/matrix.rs` reads what `Tables.matrix` writes.
"""
from __future__ import annotations

import json
import struct
from pathlib import Path

import numpy as np
import onnx
from onnx import numpy_helper

# The processor works on this many outputs at once, and on this many inputs of each.
OUTPUTS = 16
INPUTS = 8
ALIGNMENT = 64
TYPES = {"float16": "F16", "float32": "F32", "int32": "I32", "int8": "I8", "uint8": "U8"}

LAYERS = 12
SAMPLER_LAYERS = 2
LEVELS = 12
TEXT_LAYERS = 12
MAPPER_LAYERS = 8
# The composer's tables of notes expect this factor.
NOTE_GAIN = 32


class Packed:
    """Weights [inputs, outputs] in 8 bits, with a scale and a zero for every output."""

    def __init__(self, steps: np.ndarray, scale: np.ndarray, zero: np.ndarray) -> None:
        self.steps = steps
        self.scale = scale.astype(np.float32).ravel()
        self.zero = zero.astype(np.int32).ravel()

    @classmethod
    def rounded(cls, weights: np.ndarray) -> Packed:
        low = np.minimum(weights.min(0), 0).astype(np.float64)
        high = np.maximum(weights.max(0), 0).astype(np.float64)
        scale = np.maximum((high - low) / 255, 1e-14)
        zero = np.rint(-low / scale)
        steps = np.clip(np.rint(weights / scale) + zero, 0, 255).astype(np.uint8)
        return cls(steps, scale, zero)

    @classmethod
    def side_by_side(cls, *parts: Packed) -> Packed:
        """One table for everything that reads the same input."""
        return cls(
            np.concatenate([part.steps for part in parts], 1),
            np.concatenate([part.scale for part in parts]),
            np.concatenate([part.zero for part in parts]),
        )

    def times(self, factor: np.ndarray) -> Packed:
        return Packed(self.steps, self.scale * factor, self.zero)

    def values(self) -> np.ndarray:
        return (self.steps.astype(np.float32) - self.zero) * self.scale


class Tables:
    """What goes into one file."""

    def __init__(self) -> None:
        self.tables: dict[str, np.ndarray] = {}

    def add(self, name: str, values: np.ndarray) -> None:
        if name in self.tables or values.dtype.name not in TYPES:
            raise ValueError(f"cannot store {name}")
        self.tables[name] = np.ascontiguousarray(values)

    def reals(self, name: str, values: np.ndarray) -> None:
        self.add(name, values.astype(np.float32).ravel())

    def _plane(self, name: str, packed: Packed) -> None:
        inputs, outputs = packed.steps.shape
        if inputs % INPUTS or outputs % OUTPUTS:
            raise ValueError(f"{name} has an odd size")
        signed = (packed.steps ^ 0x80).view(np.int8).T
        groups = signed.reshape(outputs // OUTPUTS, OUTPUTS, inputs // INPUTS, INPUTS)
        self.add(name, groups.transpose(0, 2, 1, 3))
        self.reals(f"{name}.scale", packed.scale)
        self.add(f"{name}.zero", packed.zero - 128)

    def matrix(self, name: str, packed: Packed, bias: np.ndarray | None = None) -> None:
        self._plane(name, packed)
        self.reals(f"{name}.bias", np.zeros(len(packed.scale)) if bias is None else bias)

    def fine_matrix(self, name: str, weights: np.ndarray, bias: np.ndarray | None = None) -> None:
        """A second table holds what the first one rounds away. Together they are as exact as
        16-bit numbers."""
        coarse = Packed.rounded(weights)
        self.matrix(name, coarse, bias)
        self._plane(f"{name}.fine", Packed.rounded(weights - coarse.values()))

    def rows(self, name: str, packed: np.ndarray, scale: np.ndarray, zero: np.ndarray) -> None:
        """Numbers that are looked up by row, each with a scale and a zero of its own."""
        self.add(name, packed)
        self.reals(f"{name}.scale", scale)
        self.reals(f"{name}.zero", zero)

    def save(self, path: Path) -> Path:
        order = sorted(self.tables.items(), key=lambda entry: (-entry[1].nbytes, entry[0]))
        places, end = {}, 0
        for name, values in order:
            if values.dtype == np.int8 and end % ALIGNMENT:
                raise ValueError(f"{name} would start at an odd place")
            places[name] = {
                "dtype": TYPES[values.dtype.name],
                "shape": list(values.shape),
                "data_offsets": [end, end + values.nbytes],
            }
            end += values.nbytes
        header = json.dumps(places, separators=(",", ":")).encode()
        header += b" " * (-(len(header) + 8) % ALIGNMENT)
        with path.open("wb") as file:
            file.write(struct.pack("<Q", len(header)) + header)
            for _, values in order:
                file.write(values.tobytes())
        return path


def load_file(path: Path) -> dict[str, np.ndarray]:
    """The tables of a file that `Tables.save` wrote."""
    types = {name: np.dtype(numpy_name) for numpy_name, name in TYPES.items()}
    stored = path.read_bytes()
    (length,) = struct.unpack_from("<Q", stored)
    start = 8 + length
    tables = {}
    for name, place in json.loads(stored[8:start]).items():
        first, end = place["data_offsets"]
        values = np.frombuffer(stored[start + first : start + end], types[place["dtype"]])
        tables[name] = values.reshape(place["shape"])
    return tables


class Model:
    """The constants of a prepared Windows model."""

    def __init__(self, path: Path) -> None:
        self.graph = onnx.load(path).graph
        self.constants = {i.name: numpy_helper.to_array(i) for i in self.graph.initializer}

    def packed(self, name: str) -> Packed:
        return Packed(*self.raw(name))

    def raw(self, name: str) -> tuple[np.ndarray, np.ndarray, np.ndarray]:
        return tuple(self.constants[f"{name}:{part}"] for part in ("packed", "scale", "zero"))

    def __getitem__(self, name: str) -> np.ndarray:
        return self.constants[name]


def _transformer_layer(tables: Tables, model: Model, source: str, name: str, heads: int) -> None:
    scale = np.tile(model[f"{source}.sa.scale"], heads)
    questions = model.packed(f"{source}.sa.q_w").times(scale)
    tables.matrix(
        f"{name}.look.ask", Packed.side_by_side(questions, model.packed(f"{source}.sa.kv_w"))
    )
    tables.matrix(f"{name}.look.join", model.packed(f"{source}.sa.o_w"))
    tables.reals(f"{name}.look.before", model[f"{source}.sa_pre"])
    tables.reals(f"{name}.look.after", model[f"{source}.sa_post"])
    tables.matrix(
        f"{name}.feed.widen", model.packed(f"{source}.ffn.w1"), model[f"{source}.ffn.b1"]
    )
    tables.matrix(
        f"{name}.feed.narrow", model.packed(f"{source}.ffn.w2"), model[f"{source}.ffn.b2"]
    )
    tables.reals(f"{name}.feed.before", model[f"{source}.ffn.pre"])
    tables.reals(f"{name}.feed.after", model[f"{source}.ffn.post"])


def _composer(tables: Tables, model: Model) -> None:
    heads = 8
    names = [name for name in model.constants if name.startswith("unsqueeze_")]
    names.sort(key=lambda name: int(name.split("_")[1]))
    # What every layer remembers before any music: two keys and two values.
    empty = [model[name].reshape(heads, -1) for name in names]
    if len(empty) != 4 * LAYERS:
        raise ValueError("the composer starts with another memory")
    for layer in range(LAYERS):
        source, name = f"blocks.{layer}", f"composer.{layer}"
        _transformer_layer(tables, model, source, name, heads)
        own, style = (model[f"{source}.{part}.scale"] for part in ("sa", "ca"))
        tables.matrix(
            f"{name}.style.ask", model.packed(f"{source}.ca.q_w").times(np.tile(style, heads))
        )
        tables.matrix(f"{name}.style.join", model.packed(f"{source}.ca.o_w"))
        tables.matrix(f"{name}.style.tell", model.packed(f"{source}.ca.kv_w"))
        tables.reals(f"{name}.style.before", model[f"{source}.ca_pre"])
        tables.reals(f"{name}.style.after", model[f"{source}.ca_post"])
        own_key, own_value, style_key, style_value = empty[4 * layer : 4 * layer + 4]
        # Questions carry their scale already, and it must not reach this key.
        tables.reals(f"{name}.look.empty_key", own_key / own)
        tables.reals(f"{name}.look.empty_value", own_value)
        tables.reals(f"{name}.style.empty_key", style_key / style)
        tables.reals(f"{name}.style.empty_value", style_value)
    notes, scale, zero = model.raw("val_46")
    tables.rows("notes", notes, scale * NOTE_GAIN, zero)
    tables.rows("wishes.style", *model.raw("val_13"))
    tables.rows("wishes.rest", *model.raw("val_33"))
    tables.matrix("wishes.adapt", model.packed("mulan_adapter"))
    tables.reals("wishes.scale", model["enc_ln_s"])
    tables.reals("wishes.bias", model["enc_ln_b"])
    tables.add("wishes.style.places", model["mulan_off"].astype(np.int32))
    tables.add("wishes.rest.places", model["reg_off"].astype(np.int32))


def _sampler(tables: Tables, model: Model, notes: np.ndarray) -> None:
    if not np.array_equal(model.raw("dec_emb")[0], notes):
        raise ValueError("composer and sampler have different notes")
    for layer in range(SAMPLER_LAYERS):
        _transformer_layer(tables, model, f"blocks.{layer}", f"sampler.{layer}", 6)
    tables.matrix("sampler.adapt", model.packed("adapter"))
    tables.reals("sampler.scale", model["ln_s"])
    tables.reals("sampler.bias", model["ln_b"])
    for level in range(LEVELS):
        weights = Packed.rounded(model["logits_w"][level])
        tables.matrix(f"sampler.choose.{level}", weights, model["logits_b"][level])


def music(windows: Path, output: Path) -> Path:
    tables, composer = Tables(), Model(windows / "composer.onnx")
    _composer(tables, composer)
    _sampler(tables, Model(windows / "sampler.onnx"), composer.raw("val_46")[0])
    return tables.save(output)


def _text(tables: Tables, model: Model) -> None:
    graph = model.graph
    made_by = {name: node for node in graph.node for name in node.output}
    read_by: dict[str, list] = {}
    for node in graph.node:
        for name in node.input:
            read_by.setdefault(name, []).append(node)

    def bias(node: onnx.NodeProto) -> str:
        """The constant that is added right behind a table."""
        add = read_by[node.output[0]][0]
        return next(name for name in add.input if name in model.constants)

    def matrix(node: onnx.NodeProto) -> tuple[Packed, np.ndarray]:
        return model.packed(node.input[1]), model[bias(node)]

    def joined(*nodes: onnx.NodeProto) -> tuple[Packed, np.ndarray]:
        parts = [matrix(node) for node in nodes]
        packed = Packed.side_by_side(*(part for part, _ in parts))
        return packed, np.concatenate([values for _, values in parts])

    def role(node: onnx.NodeProto) -> str:
        return next(r for r in ("query", "key", "value", "post") if f"/{r}/add" in bias(node))

    products = [
        node
        for node in graph.node
        if node.op_type == "MatMul" and f"{node.input[1]}:packed" in model.constants
    ]
    # Six tables for every layer and three for the end, in the order of their use.
    if len(products) != 6 * TEXT_LAYERS + 3:
        raise ValueError("the text model has another shape")
    norms = [
        model[name].ravel()
        for node in graph.node
        if (node.op_type in ("Mul", "Add") and "norm" in node.output[0])
        or "ln" in node.output[0]
        for name in node.input
        if name in model.constants and model[name].size == 768
    ]
    if len(norms) != 2 * (2 * TEXT_LAYERS + 2):
        raise ValueError("the text model has other norms")
    for layer in range(TEXT_LAYERS):
        *looks, widen, narrow = products[6 * layer : 6 * layer + 6]
        by_role = {role(node): node for node in looks}
        name, scales = f"text.{layer}", norms[4 * layer : 4 * layer + 4]
        ask = joined(*(by_role[part] for part in ("query", "key", "value")))
        tables.matrix(f"{name}.ask", *ask)
        tables.matrix(f"{name}.join", *matrix(by_role["post"]))
        tables.matrix(f"{name}.widen", *matrix(widen))
        tables.matrix(f"{name}.narrow", *matrix(narrow))
        for place, values in zip(("look.scale", "look.bias", "feed.scale", "feed.bias"), scales):
            tables.reals(f"{name}.{place}", values)
    by_role = {role(node): node for node in products[-3:]}
    tables.matrix("text.end.ask", *joined(by_role["key"], by_role["value"]))
    tables.matrix("text.end.join", *matrix(by_role["post"]))
    question = next(v for v in model.constants.values() if v.shape == (1, 12, 1, 256))
    tables.reals("text.end.query", question)
    ends = ("text.end.scale", "text.end.bias", "text.out.scale", "text.out.bias")
    for name, values in zip(ends, norms[-4:]):
        tables.reals(name, values)
    pieces = next(node for node in graph.node if node.op_type == "Gather").input[0]
    tables.rows("text.pieces", *model.raw(made_by[pieces].output[0]))
    tables.reals("text.places", next(v for v in model.constants.values() if v.shape == (1, 128, 768)))


def _argument(model: Model, number: int) -> np.ndarray:
    start = f"jax2tf_arg_{number}/"
    name = next(name for name in model.constants if name.startswith(start))
    return model[name].astype(np.float32)


def _mapper(tables: Tables, model: Model) -> None:
    def ending(text: str) -> np.ndarray:
        return next(v for name, v in model.constants.items() if name.endswith(text))

    def named(text: str) -> np.ndarray:
        return next(v for name, v in model.constants.items() if text in name)

    first = model["const_fold_opt__209:half"].astype(np.float32)
    # The noise never changes, so neither does where the mapper starts.
    tables.reals("mapper.start", model["noise"] @ first + named("input_projection"))
    tables.reals("mapper.time", np.tile(model["arith.constant1"].ravel(), 2))
    tables.reals("mapper.turns", ending("query_network.layer/reshape"))
    arguments = {number: _argument(model, number) for number in range(2, 16)}
    # Which table is which follows from its place in the exported function.
    biases = _mapper_biases(model)
    for layer in range(MAPPER_LAYERS):
        name = f"mapper.{layer}"
        for part, number in (("look", 3), ("feed", 10)):
            weights = arguments[number][layer].reshape(1024, 512)
            tables.fine_matrix(f"{name}.{part}.adapt", weights, biases[f"{part}.adapt"][layer])
            tables.reals(f"{name}.{part}.scale", biases[f"{part}.scale"][layer])
        tables.fine_matrix(f"{name}.ask", arguments[5][layer].reshape(256, 1536))
        tables.fine_matrix(f"{name}.join", arguments[8][layer].reshape(256, 512).T)
        tables.fine_matrix(f"{name}.widen", arguments[12][layer], biases["widen"][layer])
        tables.fine_matrix(f"{name}.narrow", arguments[14][layer], biases["narrow"][layer])
        tables.reals(f"{name}.empty_key", biases["empty_key"][layer])
        tables.reals(f"{name}.empty_value", biases["empty_value"][layer])
    last = model["const_fold_opt__207:half"].astype(np.float32)
    tables.fine_matrix("mapper.end", last, named("output_projection"))


def _mapper_biases(model: Model) -> dict[str, np.ndarray]:
    """The small tables of all layers, found by the name of the step that cuts a layer out."""
    steps = {
        "look.adapt": "dynamic_slice8",
        "feed.adapt": "dynamic_slice18",
        "look.scale": "dynamic_slice12",
        "feed.scale": "dynamic_slice24",
        "widen": "dynamic_slice20",
        "narrow": "dynamic_slice22",
        "empty_key": "dynamic_slice15",
        "empty_value": "dynamic_slice16",
    }
    cuts = {
        node.output[0]: node.input[0]
        for node in model.graph.node
        if node.op_type == "Slice" and node.input[0] in model.constants
    }
    return {part: model[cuts[f"{step}:0"]] for part, step in steps.items()}


def _namer(tables: Tables, model: Model) -> None:
    halves = {
        node.output[0]: model[node.input[0]].astype(np.float32)
        for node in model.graph.node
        if node.op_type == "Cast" and node.input[0] in model.constants
    }
    levels = [node for node in model.graph.node if node.op_type == "Gemm"]
    if len(levels) != LEVELS:
        raise ValueError("the style quantizer has another number of levels")
    for level, node in enumerate(levels):
        # The distance to a name is |style|² - 2 · style · name + |name|².
        tables.fine_matrix(f"namer.{level}", halves[node.input[1]], model[node.input[2]])


def words(windows: Path, output: Path) -> Path:
    tables = Tables()
    _text(tables, Model(windows / "text.onnx"))
    _mapper(tables, Model(windows / "mapper.onnx"))
    _namer(tables, Model(windows / "quantizer.onnx"))
    return tables.save(output)
