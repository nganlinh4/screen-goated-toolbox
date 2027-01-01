"""python scenes.py SPLIT FIRST COUNT: text where icons are rare: tables, speech bubbles, photos, buttons, badges, vertical and half-covered text."""

import html
import json

from common import LAB
from sheets import SHORT, color, first, render, single, split, svg, word

ALL = json.loads((LAB / "fonts.json").read_text(encoding="utf-8"))
FONTS = {k: [f for i, f in enumerate(v) if (i % 5 == 2) == (split == "kept")] for k, v in ALL.items()}
CJK = "設定検索取消確認最高最低国際社会経済家電新着無料完了予約地図天気東京大阪札幌仙台名古屋那覇忘れたんだない誰かいません切符を拝見ありがとう没错好不容易才让它们过来帮我想想法子哆啦梦他们做朋友你好谢谢今天明天工资支付日期공제액지급일사원번호확인취소고마워복종해야왜그래맞아음식화악정말괜찮아"


def pick(rng, kind):
    return rng.choice(FONTS[kind])


def run(rng, least, most):
    i = rng.randrange(len(CJK) - most)
    return CJK[i : i + rng.randint(least, most)]


def font_for(rng, text):
    code = max(map(ord, text))
    kind = (
        "ko"
        if 0xAC00 <= code <= 0xD7A3 or 0x3130 <= code < 0x3190
        else "zh"
        if code >= 0x4E00
        else "ja"
        if code >= 0x3000
        else "viet"
        if 0x1E00 <= code < 0x1F00 or any(c in "ăđơưĂĐƠƯ" for c in text)
        else "other"
        if code > 0x36F
        else "latin"
    )
    return pick(rng, kind)


def number(rng):
    return rng.choice(
        [
            lambda: f"{rng.randint(0, 99)},{rng.randint(0, 9)}",
            lambda: f"{rng.randint(-20, 99)}",
            lambda: f"{rng.randint(1, 999)},{rng.randint(0, 999):03d}",
            lambda: f"{rng.randint(0, 9)}.{rng.randint(0, 99):02d}",
            lambda: "0",
            lambda: f"{rng.randint(1, 99)}%",
            lambda: f"{rng.randint(1, 99)}K",
            lambda: str(rng.randint(0, 9)),
            lambda: "#N/A",
            lambda: f"{rng.randint(0, 23)}:{rng.randint(0, 59):02d}",
        ]
    )()


def label(rng):
    return rng.choice(
        [
            lambda: number(rng),
            lambda: number(rng),
            lambda: single(rng),
            lambda: run(rng, 1, 3),
            lambda: run(rng, 2, 4),
            lambda: word(rng),
            lambda: rng.choice(SHORT),
            lambda: f"{run(rng, 1, 1)} {rng.randint(0, 99)}",
        ]
    )()


def span(rng, text, size, style=""):
    return f"<span style=\"font:{rng.choice([400, 400, 500, 700, 900])} {size}px '{font_for(rng, text)}';{style}\">{html.escape(text)}</span>"


def noise(rng):
    a, b = rng.uniform(0.004, 0.05), rng.uniform(0.004, 0.05)
    r, g, bl, k = (rng.uniform(-1.5, 1.5) for _ in range(4))
    inner = f"<svg xmlns='http://www.w3.org/2000/svg' width='600' height='600'><filter id='n'><feTurbulence type='{rng.choice(['turbulence', 'fractalNoise'])}' baseFrequency='{a:.4f} {b:.4f}' numOctaves='{rng.randint(1, 5)}' seed='{rng.randrange(9999)}'/><feColorMatrix values='{1 + r:.2f} {g:.2f} 0 0 {bl / 4:.2f} {g:.2f} {1 + k:.2f} 0 0 {r / 4:.2f} 0 {bl:.2f} {1 + g:.2f} 0 {k / 4:.2f} 0 0 0 0 1'/></filter><rect width='600' height='600' filter='url(#n)'/></svg>"
    return (
        'url("data:image/svg+xml,' + inner.replace("#", "%23").replace("<", "%3C").replace(">", "%3E") + '")'
    )


def back(rng):
    return rng.choice(
        [
            lambda: f"background:{color(rng, 5, 95)}",
            lambda: (
                f"background:linear-gradient({rng.randrange(360)}deg,{color(rng, 5, 95)},{color(rng, 5, 95)},{color(rng, 5, 95)})"
            ),
            lambda: (
                "background-image:"
                + noise(rng).replace('"', "'").replace("url('", "url(&quot;").replace("')", "&quot;)")
            ),
            lambda: (
                f"background:radial-gradient({color(rng, 5, 40)} 28%,{color(rng, 75, 100)} 32%);background-size:{(d := rng.randint(3, 8))}px {d}px"
            ),
            lambda: (
                f"background:repeating-linear-gradient({rng.randrange(180)}deg,{color(rng, 20, 50)} 0 {(d := rng.randint(4, 30))}px,{color(rng, 50, 95)} {d}px {2 * d}px)"
            ),
        ]
    )()


def table(rng, w, h):
    size = rng.choice([10, 11, 12, 13, 14, 16, 20])
    dark = rng.random() < 0.35
    edge = f"border:{rng.choice([0, 1, 1, 1, 2])}px solid {color(rng, 30, 80, 0, 30)}"
    cw, ch = round(size * rng.uniform(2.4, 5)), round(size * rng.uniform(1.25, 2.2))
    font = pick(rng, "latin")
    cells = "".join(
        f'<td style="{edge};width:{cw}px;height:{ch}px;padding:0;text-align:{rng.choice(["center", "right"])};{"background:" + color(rng, 15, 35) + ";" if dark and rng.random() < 0.1 else "background:" + color(rng, 75, 95) + ";" if rng.random() < 0.1 else ""}">{span(rng, t, size) if max(map(ord, t)) > 127 else html.escape(t)}</td>'
        + ("</tr><tr>" if i % (w // (cw + 2)) == w // (cw + 2) - 1 else "")
        for i, t in enumerate(
            label(rng) if rng.random() < 0.35 else number(rng)
            for _ in range((w // (cw + 2)) * (h // (ch + 3)))
        )
    )
    return f"<table style=\"border-collapse:collapse;font:{rng.choice([400, 400, 700])} {size}px '{font}';background:{color(rng, 4, 16, 0, 40) if dark else color(rng, 90, 100, 0, 30)};color:{color(rng, 75, 98, 0, 30) if dark else color(rng, 2, 30)}\"><tr>{cells}</tr></table>"


def bubble(rng, w, h):
    def one():
        size = rng.randint(13, 34)
        text = (
            [run(rng, 1, 6) for _ in range(rng.randint(1, 4))]
            if rng.random() < 0.7
            else [word(rng) for _ in range(rng.randint(1, 3))]
        )
        upright = rng.random() < 0.6 and ord(text[0][0]) > 0x2E80
        return f"<div style=\"background:{rng.choice(['#fff', '#fff', '#fffbe8', color(rng, 85, 100)])};border:{rng.randint(1, 4)}px solid #111;border-radius:{rng.choice(['50%', '50%', '18px', '0'])};padding:{round(size * 0.8)}px {round(size * 0.9)}px;color:#111;font:{rng.choice([400, 700, 900])} {size}px/1.25 '{font_for(rng, ''.join(text))}';{'writing-mode:vertical-rl;' if upright else 'text-align:center;'}\">{'<br>'.join(map(html.escape, text))}</div>"

    return f'<div style="width:100%;height:100%;overflow:hidden;{back(rng)};display:flex;flex-wrap:wrap;gap:{rng.randint(4, 40)}px;padding:12px;align-content:start;align-items:center">{"".join(one() for _ in range(max(1, w * h // 30000)))}</div>'


def photo(rng, w, h):
    items = []
    for _ in range(rng.randint(3, 9)):
        size = rng.randint(11, 46)
        t = label(rng)
        pale = rng.random() < 0.6
        shade = (
            f"text-shadow:0 0 {rng.randint(1, 4)}px {'#000' if pale else '#fff'};"
            if rng.random() < 0.7
            else ""
        )
        place = f"position:absolute;left:{rng.randint(0, max(1, w - 90))}px;top:{rng.randint(0, max(1, h - 50))}px;color:{color(rng, 80, 100) if pale else color(rng, 0, 30)};{shade}"
        items.append(
            span(
                rng,
                t,
                size,
                place + (f"transform:rotate({rng.randint(-12, 12)}deg);" if rng.random() < 0.25 else ""),
            )
            if rng.random() < 0.72
            else f'<i style="{place}width:{size}px;height:{size}px">{svg(rng)}</i>'
        )
    return f'<div style="position:relative;overflow:hidden;width:100%;height:100%;{back(rng)}">{"".join(items)}</div>'


def buttons(rng, w, h):
    items = []
    for _ in range(max(4, w * h // 9000)):
        size = rng.choice([10, 11, 12, 13, 14, 16, 18, 22])
        dark = rng.random() < 0.6
        radius = rng.choice([0, 2, 4, 8, 99])
        fill = (
            rng.choice(
                [
                    color(rng, 25, 50, 30, 95),
                    f"linear-gradient({color(rng, 40, 65, 30, 95)},{color(rng, 20, 45, 30, 95)})",
                ]
            )
            if dark
            else rng.choice([color(rng, 80, 96), "#ddd", "transparent"])
        )
        kind = rng.random()
        picture = f'<i style="width:{round(size * 1.3)}px;height:{round(size * 1.3)}px">{svg(rng)}</i>'
        words = span(rng, label(rng), size)
        body = words if kind < 0.55 else picture if kind < 0.8 else picture + words
        items.append(
            f'<div style="display:inline-flex;gap:{rng.randint(3, 9)}px;align-items:center;margin:{rng.randint(3, 12)}px;padding:{rng.randint(1, 9)}px {rng.randint(3, 18)}px;border-radius:{radius}px;background:{fill};border:{rng.choice([0, 0, 1])}px solid #888;color:{"#fff" if dark else color(rng, 5, 35)}">{body}</div>'
        )
    return f'<div style="width:100%;height:100%;overflow:hidden;display:flex;flex-wrap:wrap;align-content:start;align-items:center;background:{color(rng, 88, 100, 0, 30) if rng.random() < 0.6 else color(rng, 4, 20, 0, 30) + ";color:#ddd"}">{"".join(items)}</div>'


CHARTS = [
    "あいうえおかきくけこさしすせそたちつてとなにぬねのはひふへほまみむめもやゆよらりるれろわをんっゃゅょへへ",
    "アイウエオカキクケコサシスセソタチツテトナニヌネノハヒフヘホマミムメモヤユヨラリルレロワヲンーッャュョへ",
    "가나다라마바사아자차카타파하거너더러머버서어저처커터퍼허ㄱㄴㄷㄹㅁㅂㅅㅇㅈㅊㅋㅌㅍㅎㅏㅑㅓㅕㅗㅛㅜㅠㅡㅣ",
    "一二三四五六七八九十人口山川田日月火水木金土上下左右中大小入出目耳手足力王玉石竹米糸貝車雨青早白百千了丁入八个工士干于之也门户",
    "ABCDEFGHIJKLMNOPQRSTUVWXYZOQCGUVXLTIH",
    "abcdefghijklmnopqrstuvwxyzocvxsuwilj",
    "0123456789068900",
    "АБВГДЕЖЗИЙКЛМНОПРСТУФХЦЧШЩЪЫЬЭЮЯ",
    "ΑΒΓΔΕΖΗΘΙΚΛΜΝΞΟΠΡΣΤΥΦΧΨΩ",
    "+-=*/<>?!#%&@^~|()[]{}.,:;$",
]


def chart(rng, w, h):
    """Single characters in rows, as in kana tables, flash cards, keypads and crosswords."""
    letters = rng.choice(CHARTS)
    size = rng.randint(12, 46)
    pitch = round(size * rng.uniform(1.6, 3.6))
    dark = rng.random() < 0.4
    font = font_for(rng, letters[0] if ord(letters[0]) > 127 else "A")
    boxed = rng.random() < 0.3
    start = rng.randrange(len(letters))
    order = [
        letters[(start + i) % len(letters)] if rng.random() < 0.8 else rng.choice(letters)
        for i in range((w // pitch) * (h // pitch))
    ]
    cell = f"width:{pitch}px;height:{pitch}px;display:grid;place-items:center;" + (
        f"border:1px solid {color(rng, 40, 70, 0, 20)};" if boxed else ""
    )
    return f"<div style=\"width:100%;height:100%;overflow:hidden;display:flex;flex-wrap:wrap;align-content:start;font:{rng.choice([300, 400, 400, 700, 900])} {size}px '{font}';background:{color(rng, 3, 30, 0, 60) if dark else color(rng, 80, 100, 0, 60)};color:{color(rng, 75, 100, 0, 60) if dark else color(rng, 2, 35, 0, 80)}\">{''.join(f'<span style="{cell}">{html.escape(c)}</span>' for c in order)}</div>"


def counters(rng, w, h):
    size = rng.choice([11, 12, 13, 14, 16, 18])
    dark = rng.random() < 0.6
    gap = rng.randint(2, 10)
    items = "".join(
        f'<div style="display:flex;align-items:center;gap:{gap}px;margin:{rng.randint(5, 14)}px {rng.randint(8, 30)}px"><i style="width:{round(size * 1.35)}px;height:{round(size * 1.35)}px">{svg(rng)}</i>{span(rng, number(rng), size) if rng.random() < 0.8 else ""}</div>'
        for _ in range(w * h // 5000)
    )
    return f'<div style="width:100%;height:100%;overflow:hidden;display:flex;flex-wrap:wrap;align-content:start;background:{color(rng, 3, 14, 0, 40) if dark else color(rng, 92, 100, 0, 30)};color:{color(rng, 60, 95, 0, 40) if dark else color(rng, 10, 45, 0, 50)}">{items}</div>'


CHARTED = first >= 20000


def scene(rng, width, height):
    columns, rows = rng.choice([(1, 1), (2, 2), (2, 2), (3, 2), (3, 3)])
    w, h = width // columns, height // rows
    cells = []
    for r in range(rows):
        for c in range(columns):
            make = (
                rng.choice([chart, chart, buttons])
                if CHARTED
                else rng.choices([table, bubble, photo, buttons, counters], [4, 4, 3, 4, 3])[0]
            )
            cells.append(
                f'<section style="left:{c * w}px;top:{r * h}px;width:{w}px;height:{h}px">{make(rng, w, h)}</section>'
            )
    covers = "".join(
        f'<div class=cover style="position:absolute;left:{rng.randint(0, width)}px;top:{rng.randint(0, height)}px;width:{rng.randint(40, 300)}px;height:{rng.randint(20, 160)}px;{back(rng)}"></div>'
        for _ in range(rng.choice([0, 0, 2, 5]))
    )
    return f"<!doctype html><meta charset=utf-8><style>*{{margin:0;box-sizing:border-box}}body{{width:{width}px;height:{height}px;overflow:hidden;position:relative;background:#888}}section{{position:absolute;overflow:hidden;white-space:nowrap}}i{{display:inline-block;flex:none;line-height:0}}i svg{{width:100%;height:100%;display:block}}</style>{''.join(cells)}{covers}"


if __name__ == "__main__":
    render(scene)
