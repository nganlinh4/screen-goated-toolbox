"""Restates the Windows sound decoder for the phone's graphics chip (LiteRT).

The weights and the math stay the same. What a graphics chip does badly moves out: the sum
over the tokens in front and the way from a spectrum to samples behind it, which
`native/live_music_worker/src/phone/{codes,waves}.rs` do. This needs TensorFlow, so it runs
on its own and not as a part of the packager:

    python scripts/live_music_phone_sound.py <sound.onnx> <output folder> <reference>
"""
from __future__ import annotations

import argparse
import os
import tempfile
from collections.abc import Iterator
from pathlib import Path

import numpy as np

from dev_cache_paths import package_job_parent
from live_music_phone_models import Model, Tables, load_file

os.environ["CUDA_VISIBLE_DEVICES"] = "-1"
os.environ["TF_CPP_MIN_LOG_LEVEL"] = "2"
import tensorflow as tf  # noqa: E402

# A run of the chip makes one block, because starting a run costs as much as a step.
STEPS = 4
FRAMES = 4 * STEPS
FIRST_TOKEN = 6
CODE = 256
SIDES = ("l", "r")
# Layers in front of the part that runs once for each side.
SHARED = 8
# What each layer of a side is divided by, after its widening and at its end. The chip
# calculates with 16 bits, which end at 65504, and the loudest music comes close to that
# otherwise. Powers of two round nothing.
DIVISORS = {
    "g0": (4, 4),
    "g1": (8, 16),
    "g2": (32, 32),
    "g3": (64, 128),
    "g4": (256, 1024),
    "g5": (2048, 128),
}
# Name, how much longer and how much wider, and whether its shortcut has weights.
STAGES = (
    ("g0", 2, 2, True),
    ("g1", 1, 2, False),
    ("g2", 1, 2, False),
    ("g3", 1, 3, True),
    ("g4", 1, 2, False),
    ("g5", 1, 2, True),
)
# What the decoder carries from one run to the next: rows, columns, channels.
CARRIED = {
    "u0a": (2, 5, 512),
    "u0b": (2, 5, 512),
    "u1a": (2, 5, 1024),
    "u1b": (2, 5, 1024),
}
for stage, columns, channels in (
    ("g0", 10, 256),
    ("g1", 20, 256),
    ("g2", 40, 256),
    ("g3", 120, 128),
    ("g4", 240, 128),
    ("g5", 480, 64),
):
    for side in SIDES:
        CARRIED[f"{stage}a_{side}"] = CARRIED[f"{stage}b_{side}"] = (2, columns, channels)
for side in SIDES:
    CARRIED[f"gout_{side}"] = (6, 480, 64)


class Weights:
    def __init__(self, path: Path) -> None:
        model = Model(path)
        nodes = model.graph.node
        constants = dict(model.constants)
        for node in nodes:
            if node.op_type == "Cast" and node.input[0] in constants:
                constants[node.output[0]] = constants[node.input[0]]

        def given(node, place: int) -> np.ndarray | None:
            if len(node.input) <= place:
                return None
            return constants[node.input[place]].astype(np.float32)

        def added(node) -> np.ndarray | None:
            found = [constants[name] for name in node.input if name in constants]
            fits = [v for v in found if v.ndim == 4 and v.shape[0] == 1 and v.size > 1]
            return fits[0].astype(np.float32).ravel() if fits else None

        layers = [node for node in nodes if node.op_type in ("Conv", "ConvTranspose")]
        self.layers = [(given(node, 1), given(node, 2)) for node in layers]
        biases = [added(node) for node in nodes if node.op_type == "Add"]
        self.biases = [bias for bias in biases if bias is not None]
        self.codes = next(
            constants[node.input[0]] for node in nodes if node.op_type == "GatherND"
        )
        waves = [constants[node.input[1]] for node in nodes if node.op_type == "MatMul"]
        # The lowest tone is a straight line, so its row is the window itself. Each sample
        # is the mean of two frames.
        self.window = 0.5 * waves[0][0].astype(np.float32)


class Decoder(tf.Module):
    """The layers of the decoder in the order of the original."""

    def __init__(self, weights: Weights) -> None:
        super().__init__()
        self.weights = weights
        self.before: dict[str, tf.Tensor] = {}
        self.after: dict[str, tf.Tensor] = {}
        self.layers: Iterator = iter(())
        self.biases: Iterator = iter(())

    def start_at(self, layer: int, bias: int) -> None:
        self.layers = iter(self.weights.layers[layer:])
        self.biases = iter(self.weights.biases[bias:])

    def mix(self, x: tf.Tensor, margin: int = 0, held: int = 1, out: int = 1) -> tf.Tensor:
        """A convolution. `x` is divided by `held`, and the result by `out`."""
        kernel, bias = next(self.layers)
        if margin:
            x = tf.pad(x, [[0, 0], [0, 0], [margin, margin], [0, 0]])
        x = tf.nn.conv2d(x, kernel.transpose(2, 3, 1, 0) * (held / out), 1, "VALID")
        return tf.nn.bias_add(x, bias / out)

    def with_past(self, name: str, x: tf.Tensor) -> tf.Tensor:
        x = tf.concat([self.before[name], x], 1)
        self.after[name] = x[:, -CARRIED[name][0] :]
        return x

    def widen(
        self, name: str, x: tf.Tensor, longer: int, wider: int, held: int = 1, out: int = 1
    ) -> tf.Tensor:
        """A transposed convolution. Its last rows belong to the next run."""
        kernel, _ = next(self.layers)
        _, rows, columns, _ = x.shape
        height, width = kernel.shape[2:]
        tail = height - longer if longer > 1 else height - 1
        shape = [1, (rows - 1) * longer + height, (columns - 1) * wider + width, kernel.shape[1]]
        kernel = kernel.transpose(2, 3, 1, 0) * (held / out)
        x = tf.nn.conv2d_transpose(x, kernel, shape, [longer, wider], "VALID")
        x = x[:, :, 1 : 1 + columns * wider]
        x = tf.concat([x[:, :tail] + self.before[name], x[:, tail:]], 1)
        self.after[name] = x[:, rows * longer :]
        return x[:, : rows * longer] + next(self.biases) / out

    def shared(self, x: tf.Tensor) -> tf.Tensor:
        self.start_at(0, 0)
        direct = self.mix(x)
        x = direct + self.mix(tf.nn.elu(self.mix(x)))
        x = tf.reshape(x, [1, STEPS, 5, 512])
        y = self.mix(self.with_past("u0a", tf.nn.elu(x)), 1)
        x = self.mix(self.with_past("u0b", tf.nn.elu(y)), 1) + x
        y = self.widen("u1a", tf.nn.elu(x), 2, 1)
        y = self.mix(self.with_past("u1b", tf.nn.elu(y)), 1)
        return y + repeat(self.mix(x), 2, 1)

    def side(self, side: str, x: tf.Tensor) -> tf.Tensor:
        self.start_at(SHARED, 1)
        held = 1
        for name, longer, wider, weighted in STAGES:
            middle, end = DIVISORS[name]
            y = self.widen(f"{name}a_{side}", elu(x, held), longer, wider, held, middle)
            y = self.mix(self.with_past(f"{name}b_{side}", elu(y, middle)), 1, middle, end)
            x = self.mix(x, 0, held, end) if weighted else x * (held / end)
            x, held = y + repeat(x, longer, wider), end
        return self.mix(self.with_past(f"gout_{side}", elu(x, held)), 3, held)

    def run(self, x: tf.Tensor, **carried: tf.Tensor) -> dict[str, tf.Tensor]:
        self.before = carried
        x = self.shared(x)
        # One side after the other: as a batch of two, the results of a Mali chip are wrong.
        half = x.shape[-1] // 2
        halves = (x[..., :half], x[..., half:])
        spectrum = tf.concat([self.side(*pair) for pair in zip(SIDES, halves)], 1)
        return {"spectrum": spectrum, **{f"new_{name}": v for name, v in self.after.items()}}


def elu(x: tf.Tensor, held: int) -> tf.Tensor:
    """The curve at `x * held`, divided by `held`."""
    if held == 1:
        return tf.nn.elu(x)
    return tf.nn.relu(x) + tf.nn.elu(tf.minimum(x, 0.0) * held) / held


def repeat(x: tf.Tensor, longer: int, wider: int) -> tf.Tensor:
    size = [x.shape[1] * longer, x.shape[2] * wider]
    return tf.compat.v1.image.resize_nearest_neighbor(x, size)


def convert(weights: Weights) -> bytes:
    decoder = Decoder(weights)
    shapes = {name: tf.TensorSpec((1, *shape), name=name) for name, shape in CARRIED.items()}
    run = tf.function(decoder.run, autograph=False)
    signature = run.get_concrete_function(x=tf.TensorSpec((1, STEPS, 1, CODE), name="x"), **shapes)
    with tempfile.TemporaryDirectory(dir=package_job_parent(), prefix="sgt-phone-sound-") as folder:
        tf.saved_model.save(decoder, folder, signatures={"serving_default": signature})
        converter = tf.lite.TFLiteConverter.from_saved_model(folder)
        converter.optimizations = [tf.lite.Optimize.DEFAULT]
        converter.target_spec.supported_types = [tf.float16]
        return converter.convert()


def play(model: bytes, weights: Weights, tokens: np.ndarray) -> np.ndarray:
    """What `codes.rs` and `waves.rs` do around the chip. Returns samples [time, side]."""
    run = tf.lite.Interpreter(model_content=model, num_threads=2).get_signature_runner()
    carried = {name: np.zeros((1, *shape), np.float32) for name, shape in CARRIED.items()}
    codes, tail, samples = weights.codes.astype(np.float32), np.zeros((2, 480)), []
    for start in range(0, len(tokens), STEPS):
        x = codes[tokens[start : start + STEPS] - FIRST_TOKEN].sum(1)
        made = run(x=x.reshape(1, STEPS, 1, CODE), **carried)
        carried = {name: made[f"new_{name}"] for name in carried}
        tones = np.zeros((2, FRAMES, 481), np.complex64)
        tones[..., :480] = made["spectrum"].reshape(2, FRAMES, 480, 2) @ np.array([1, 1j])
        frames = np.fft.irfft(tones, norm="forward") * weights.window
        for frame in range(FRAMES):
            samples.append(frames[:, frame, :480] + tail)
            tail = frames[:, frame, 480:]
    return np.concatenate(samples, 1).T


def check(model: bytes, weights: Weights, reference: Path) -> None:
    """Fails unless the samples are those of `live_music_phone_reference.py`."""
    tables = load_file(reference)
    wanted = tables["sound"].reshape(-1, 2)
    made = play(model, weights, tables["tokens"].reshape(-1, 12))
    distance = 10 * np.log10(np.mean(wanted**2) / np.mean((made - wanted) ** 2))
    print(f"the difference is {distance:.1f} dB below the music")
    if distance < 60:
        raise ValueError("the decoder sounds different from the original")


def sound(source: Path, output: Path, reference: Path) -> None:
    weights = Weights(source)
    model = convert(weights)
    check(model, weights, reference)
    (output / "sound.tflite").write_bytes(model)
    tables = Tables()
    tables.add("codes", weights.codes.astype(np.float16))
    tables.reals("window", weights.window)
    tables.save(output / "sound.safetensors")


def main() -> None:
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("source", type=Path)
    parser.add_argument("output", type=Path)
    parser.add_argument("reference", type=Path, help="reference-music.safetensors")
    given = parser.parse_args()
    sound(given.source, given.output, given.reference)


if __name__ == "__main__":
    main()
