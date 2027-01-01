"""Prepares the live music models so one set of files serves both engines.

Large weights are stored in 8 bits behind a `DequantizeLinear`. OpenVINO keeps them that
way on the processor, and ONNX Runtime unpacks them while loading for a graphics card.
The sound decoder keeps 16-bit weights, because it works on the sound itself.
"""
from __future__ import annotations

from pathlib import Path

import numpy as np
import onnx
from onnx import TensorProto, helper, numpy_helper

# Smaller weights save nothing worth their loss.
LARGE = 1 << 16
OPSET = 18


def load(path: Path) -> onnx.ModelProto:
    model = onnx.load(path)
    if [entry.version for entry in model.opset_import if entry.domain == ""] != [OPSET]:
        raise ValueError(f"unexpected ONNX version in {path.name}")
    return model


def save(model: onnx.ModelProto, path: Path) -> None:
    for initializer in model.graph.initializer:
        initializer.ClearField("external_data")
        initializer.ClearField("data_location")
    onnx.save_model(model, path)
    onnx.checker.check_model(str(path))


def _readers(graph: onnx.GraphProto) -> dict[str, list[tuple[onnx.NodeProto, int]]]:
    readers: dict[str, list[tuple[onnx.NodeProto, int]]] = {}
    for node in graph.node:
        for index, name in enumerate(node.input):
            readers.setdefault(name, []).append((node, index))
    return readers


def _channel(node: onnx.NodeProto, index: int) -> int | None:
    """The side of a weight that gets its own scale, or None to leave it alone."""
    if node.op_type == "MatMul" and index == 1:
        return 1
    if node.op_type == "Gemm" and index == 1:
        transposed = any(a.name == "transB" and a.i for a in node.attribute)
        return 0 if transposed else 1
    if node.op_type in ("Gather", "GatherND") and index == 0:
        return 0
    return None


def pack_weights(model: onnx.ModelProto) -> int:
    """Stores the large tables and matrices in 8 bits. Returns how many."""
    graph = model.graph
    readers = _readers(graph)
    nodes, tensors, packed = [], [], 0
    for initializer in graph.initializer:
        channels = {_channel(*use) for use in readers.get(initializer.name, [])}
        sides = list(initializer.dims)
        if (
            initializer.data_type != TensorProto.FLOAT
            or len(sides) != 2
            or sides[0] * sides[1] < LARGE
            or len(channels) != 1
            or None in channels
        ):
            tensors.append(initializer)
            continue
        axis = channels.pop()
        weights = numpy_helper.to_array(initializer)
        # Zero must stay exactly zero, so the range always includes it.
        low = np.minimum(weights.min(1 - axis), 0).astype(np.float64)
        high = np.maximum(weights.max(1 - axis), 0).astype(np.float64)
        scale = np.maximum((high - low) / 255, 1e-12).astype(np.float32)
        zero = np.clip(np.rint(-low / scale), 0, 255).astype(np.uint8)
        shape = [-1, 1] if axis == 0 else [1, -1]
        steps = np.rint(weights / scale.reshape(shape)) + zero.reshape(shape)
        name = initializer.name
        tensors += [
            numpy_helper.from_array(np.clip(steps, 0, 255).astype(np.uint8), f"{name}:packed"),
            numpy_helper.from_array(scale, f"{name}:scale"),
            numpy_helper.from_array(zero, f"{name}:zero"),
        ]
        nodes.append(
            helper.make_node(
                "DequantizeLinear",
                [f"{name}:packed", f"{name}:scale", f"{name}:zero"],
                [name],
                f"{name}:unpack",
                axis=axis,
            )
        )
        packed += 1
    _replace(graph, tensors, nodes)
    return packed


def halve_weights(model: onnx.ModelProto) -> int:
    """Stores the large weights in 16 bits. Returns how many."""
    nodes, tensors, halved = [], [], 0
    for initializer in model.graph.initializer:
        if initializer.data_type != TensorProto.FLOAT or np.prod(initializer.dims) < LARGE:
            tensors.append(initializer)
            continue
        weights = numpy_helper.to_array(initializer)
        if np.abs(weights).max() > np.finfo(np.float16).max:
            raise ValueError(f"{initializer.name} does not fit in 16 bits")
        name = initializer.name
        tensors.append(numpy_helper.from_array(weights.astype(np.float16), f"{name}:half"))
        nodes.append(
            helper.make_node("Cast", [f"{name}:half"], [name], f"{name}:unpack", to=TensorProto.FLOAT)
        )
        halved += 1
    _replace(model.graph, tensors, nodes)
    return halved


def _replace(graph: onnx.GraphProto, tensors: list, first: list, rest: list | None = None) -> None:
    """Sets the constants of a graph and puts nodes in front of the others."""
    nodes = first + list(graph.node if rest is None else rest)
    tensors = list(tensors)
    del graph.node[:]
    graph.node.extend(nodes)
    del graph.initializer[:]
    graph.initializer.extend(tensors)


def unroll_loop(model: onnx.ModelProto, turns: int) -> None:
    """Writes out the only loop of a model, which always runs the same number of times."""
    graph = model.graph
    loops = [node for node in graph.node if node.op_type == "Loop"]
    if len(loops) != 1:
        raise ValueError("expected exactly one loop")
    loop = loops[0]
    body = next(a.g for a in loop.attribute if a.name == "body")
    known = {initializer.name for initializer in graph.initializer}
    graph.initializer.extend(i for i in body.initializer if i.name not in known)
    fixed = {i.name for i in body.initializer}
    carried = list(loop.input[2:])
    if len(body.input) != 2 + len(carried) or len(body.output) != 1 + len(carried):
        raise ValueError("unexpected loop shape")
    written = []
    for turn in range(turns):
        names = dict(zip([entry.name for entry in body.input[2:]], carried))
        for node in body.node:
            copy = onnx.NodeProto()
            copy.CopyFrom(node)
            copy.name = f"turn{turn}:{len(written)}"
            del copy.input[:]
            copy.input.extend(names.get(name, name) for name in node.input)
            del copy.output[:]
            for name in node.output:
                if name in fixed:
                    raise ValueError("a loop step overwrites a constant")
                names[name] = f"{name}:{turn}"
                copy.output.append(names[name])
            written.append(copy)
        carried = [names.get(entry.name, entry.name) for entry in body.output[1:]]
    ends = dict(zip(loop.output, carried))
    nodes = []
    for node in graph.node:
        if node is loop or node.op_type == "Loop":
            nodes += written
            continue
        renamed = [ends.get(name, name) for name in node.input]
        del node.input[:]
        node.input.extend(renamed)
        nodes.append(node)
    for output in graph.output:
        if output.name in ends:
            raise ValueError("the loop result is a model output")
    kept = _reachable(nodes, {output.name for output in graph.output})
    used = {name for node in kept for name in node.input}
    _replace(graph, [i for i in graph.initializer if i.name in used], [], kept)


def _reachable(nodes: list, wanted: set[str]) -> list:
    """The nodes the outputs need, in order."""
    kept = []
    for node in reversed(nodes):
        if wanted.intersection(node.output):
            wanted.update(node.input)
            kept.append(node)
    return kept[::-1]


def rename_ends(model: onnx.ModelProto, inputs: dict[str, str], outputs: list[str]) -> None:
    """Gives the exported inputs and outputs short, stable names."""
    graph = model.graph
    names = dict(inputs) | {
        entry.name: new for entry, new in zip(graph.output, outputs, strict=True)
    }
    for entry in [*graph.input, *graph.output]:
        entry.name = names.get(entry.name, entry.name)
    for node in graph.node:
        for field in (node.input, node.output):
            renamed = [names.get(name, name) for name in field]
            del field[:]
            field.extend(renamed)


def fix_input(model: onnx.ModelProto, name: str, values: np.ndarray) -> None:
    """Turns an input that always gets the same values into a constant."""
    graph = model.graph
    entry = next(entry for entry in graph.input if entry.name == name)
    shape = [side.dim_value for side in entry.type.tensor_type.shape.dim]
    graph.input.remove(entry)
    graph.initializer.append(numpy_helper.from_array(values.reshape(shape), name))
