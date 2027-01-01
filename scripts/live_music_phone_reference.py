"""Writes down what the Windows live music models answer, to compare the phone's code with.

The music changes its style and its drums on the way. The ignored tests of
`native/live_music_worker/src/phone` read the files:

    python scripts/live_music_phone_reference.py <mrt2-small> <phone models>
"""
from __future__ import annotations

import argparse
import json
import unicodedata
from pathlib import Path

import numpy as np
import onnxruntime

from live_music_phone_models import Tables

STEPS = 180
# Style and drums from each step on.
PROGRAM = (
    (0, "Bossa Nova", True),
    (60, "Thrash", True),
    (100, "Thrash", False),
    (130, "nhạc vàng", True),
)
LAYERS = 12
PLACES = 41
MEMORIES = ("self_k", "self_v", "cross_k", "cross_v")
TOKENS = 12
CHOICES = 1024
HIDDEN = -1e9
# Texts as listeners write them. The first ones are on the page's own pads.
TEXTS = """Bossa Nova|Lo-fi|Lush Strings|Trip Hop|Chillwave|Funk|City Pop|Drum and Bass|Neo Soul
Shoegaze|Chiptune|Post Punk|K Pop|Phonk|Dubstep|Sparkling Arpeggios|Staccato Rhythms|Punchy Kick
Thrash|Baile Funk|Vietnamese Military March|Vinahouse Vietnamese EDM|music|nhạc vàng
nhạc đỏ quê hương|vọng cổ|Nhạc trẻ sôi động|한국 전통 음악|케이팝 댄스|발라드|日本の伝統音楽|シティポップ|演歌
中国古典音乐|粤语流行|música clásica|reggaetón|chanson française|Musik für Kinder|русский рок
موسيقى عربية|हिंदी फिल्मी गाने|soft piano in the rain|a fast violin solo, angry
8-bit video game boss fight|solo cello|🎸 guitar!!|Lo-Fi HIP HOP beats to study|x
90 bpm deep dub techno with warm pads and a vinyl crackle
aggressive distorted trap with 808 bass and dark choir|sáo trúc và đàn tranh"""


class Session:
    def __init__(self, path: Path) -> None:
        options = onnxruntime.SessionOptions()
        options.intra_op_num_threads = 4
        options.log_severity_level = 3
        # As the worker on Windows opens them.
        options.add_session_config_entry("session.disable_quant_qdq", "1")
        self.session = onnxruntime.InferenceSession(
            path, options, providers=["CPUExecutionProvider"]
        )

    def silence(self) -> dict[str, np.ndarray]:
        """Zeros for every input."""
        types = {"tensor(float)": np.float32, "tensor(int64)": np.int64}
        inputs = self.session.get_inputs()
        return {entry.name: np.zeros(entry.shape, types[entry.type]) for entry in inputs}

    def __call__(self, **inputs: np.ndarray) -> dict[str, np.ndarray]:
        names = [output.name for output in self.session.get_outputs()]
        return dict(zip(names, self.session.run(names, inputs)))


class Words:
    """`src/words.rs` in short."""

    def __init__(self, path: Path) -> None:
        listed = json.loads(path.read_text("utf-8"))
        self.bytes = listed["bytes"]
        self.pieces = {
            piece: (listed["first"] + index, score)
            for index, (piece, score) in enumerate(listed["pieces"])
        }
        self.unknown = min(score for _, score in listed["pieces"]) - 10

    def split(self, text: str) -> list[int]:
        words = unicodedata.normalize("NFKC", text.lower()).split()
        text = "".join(f"\u2581{word}" for word in words)
        best = [(0.0, 0, None)] + [(-np.inf, 0, None)] * len(text)
        for start in range(len(text)):
            for end in range(start + 1, min(len(text), start + 40) + 1):
                found = self.pieces.get(text[start:end])
                if found is None and end == start + 1:
                    found = (None, self.unknown)
                if found and best[start][0] + found[1] > best[end][0]:
                    best[end] = (best[start][0] + found[1], start, found[0])
        pieces, end = [], len(text)
        while end:
            _, start, piece = best[end]
            letters = [self.bytes + byte for byte in text[start:end].encode()]
            pieces[:0] = letters if piece is None else [piece]
            end = start
        return [1, *pieces[:127]]


class Meaning:
    def __init__(self, models: Path) -> None:
        self.words = Words(models / "vocabulary.json")
        names = ("text", "mapper", "quantizer")
        self.text, self.mapper, self.namer = (Session(models / f"{n}.onnx") for n in names)

    def style(self, text: str) -> np.ndarray:
        pieces = self.words.split(text)
        ids, empty = np.zeros((1, 128), np.int32), np.ones((1, 128), np.float32)
        ids[0, : len(pieces)] = pieces
        empty[0, : len(pieces)] = 0
        meaning = self.text(ids=ids, paddings=empty)["embedding"]
        sound = self.mapper(embedding=meaning)["style"]
        return self.namer(style=sound / np.linalg.norm(sound))["tokens"].ravel()


def _wishes(style: np.ndarray, drums: bool) -> np.ndarray:
    """`src/score.rs`."""
    wishes = np.full(144, 6, np.int64)
    wishes[:TOKENS] = style + 7
    wishes[-3:] = 20, 24, 12
    if not drums:
        wishes[140] = 7
    return wishes


def _play(models: Path, styles: dict[str, np.ndarray]) -> Tables:
    composer, sampler = Session(models / "composer.onnx"), Session(models / "sampler.onnx")
    inputs = composer.silence()
    inputs["cache_bias"][:] = HIDDEN
    chance = np.random.default_rng(5)
    played, scores = [], []
    for step in range(STEPS):
        _, text, drums = next(part for part in reversed(PROGRAM) if part[0] <= step)
        inputs["cond"].reshape(-1)[:] = _wishes(styles[text], drums)
        heard = composer(**inputs)
        place = step % PLACES
        for name in MEMORIES:
            layers = inputs[name].reshape(LAYERS, PLACES, -1)
            layers[:, place] = heard[f"new_{name}"].reshape(LAYERS, -1)
        inputs["cache_bias"].reshape(-1)[place] = 0
        chosen = sampler(
            hidden=heard["hidden"],
            gumbel=chance.gumbel(size=(TOKENS, CHOICES)).astype(np.float32),
            temperature=np.array([1.3], np.float32),
            top_k=np.array([40], np.int64),
            forced=np.full(TOKENS, -1, np.int64),
        )
        inputs["prev_tokens"].reshape(-1)[:] = chosen["tokens"].ravel()
        played.append(chosen["tokens"].ravel())
        scores.append(chosen["logits"].reshape(TOKENS, CHOICES))
    tables = Tables()
    tables.add("tokens", np.array(played, np.int32))
    tables.reals("scores", np.array(scores))
    tables.reals("sound", _sound(models, played))
    starts = [(start, drums, *styles[text]) for start, text, drums in PROGRAM]
    tables.add("program", np.array(starts, np.int32))
    return tables


def _sound(models: Path, played: list[np.ndarray]) -> np.ndarray:
    decoder = Session(models / "sound.onnx")
    inputs = decoder.silence()
    inputs["gate"][:] = 1
    steps = []
    for tokens in played:
        made = decoder(**{**inputs, "tokens": tokens.reshape(inputs["tokens"].shape)})
        inputs.update({n[4:]: value for n, value in made.items() if n.startswith("new_")})
        steps.append(made["audio"].reshape(2, -1).T)
    return np.concatenate(steps)


def main() -> None:
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("windows", type=Path)
    parser.add_argument("output", type=Path)
    given = parser.parse_args()
    meaning = Meaning(given.windows)
    texts = TEXTS.replace("\n", "|").split("|")
    styles = {text: meaning.style(text) for text in texts}
    listed = [{"text": text, "style": style.tolist()} for text, style in styles.items()]
    names = json.dumps(listed, ensure_ascii=False, indent=1)
    (given.output / "reference-styles.json").write_text(names + "\n", "utf-8")
    _play(given.windows, styles).save(given.output / "reference-music.safetensors")


if __name__ == "__main__":
    main()
