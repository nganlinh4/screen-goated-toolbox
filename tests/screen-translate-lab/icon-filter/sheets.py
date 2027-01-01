"""python sheets.py SPLIT FIRST COUNT: renders practice screens with the truth of every letter and icon."""

import html
import json
import random
import re
import sys

from common import KEPT, LAB, LEARN, icons, shapes
from playwright.sync_api import sync_playwright

split, first, count = sys.argv[1], int(sys.argv[2]), int(sys.argv[3])
families = list(LEARN if split == "learn" else KEPT)
ICONS = {f: icons(f) for f in families}
MARKS = {f: shapes(f) for f in families}
FONTS = {
    "learn": [
        "Segoe UI",
        "Arial",
        "Calibri",
        "Tahoma",
        "Consolas",
        "Times New Roman",
        "Cambria",
        "Courier New",
        "Bahnschrift",
        "Malgun Gothic",
        "Yu Gothic UI",
        "Microsoft YaHei UI",
        "Leelawadee UI",
        "Nirmala UI",
        "Segoe UI Light",
        "Segoe UI Black",
        "Century Gothic",
        "Franklin Gothic Medium",
        "Candara",
        "SimSun",
    ],
    "kept": [
        "Verdana",
        "Georgia",
        "Trebuchet MS",
        "Segoe UI Semibold",
        "Lucida Console",
        "Corbel",
        "Constantia",
        "Microsoft JhengHei UI",
        "MS Gothic",
        "Sylfaen",
        "Gadugi",
        "Ebrima",
    ],
}[split]
WORDS = {
    "latin": "Home Explore Notifications Follow Chat Calls History Premium Profile More Settings Search File Edit View Help Open Save Share Delete Copy Library Playlists Downloads Messages Photos Groups Events Saved Music Sports News Live Gaming Orders Wallet Account Privacy Security Display Sound Network Battery Storage Apps Camera Map Weather Trang Accueil Recherche Messages Einstellungen Suche Nachrichten Inicio Buscar Mensajes Perfil Ajustes Ana Ara Mesajlar".split(),
    "viet": "Trang chủ|Khám phá|Thông báo|Theo dõi|Trò chuyện|Cuộc gọi|Lịch sử|Hồ sơ|Cài đặt|Tìm kiếm|Thêm|Lưu|Chia sẻ|Ảnh|Nhạc".split(
        "|"
    ),
    "cjk": "ホーム 検索 通知 設定 履歴 首页 搜索 消息 我的 设置 收藏 写真 音楽 地図 天気 保存 共有".split(),
    "hangul": "홈 검색 알림 설정 프로필 기록 더보기 사진 음악 저장 공유 친구".split(),
    "other": "Главная Поиск Сообщения Настройки Друзья หน้าแรก ค้นหา ข้อความ ตั้งค่า الرئيسية بحث الرسائل होम खोज संदेश Αρχική Αναζήτηση".split(),
}
SINGLE = {
    "latin": list("ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz"),
    "round": list("OOQQCGD0068869ooeaU"),
    "digits": list("0123456789"),
    "cjk": list(
        "口日田中国大小人入八十上下左右月火水木金土東西南北高低新旧男女出入開閉止停心力工王玉目白百品回図四西円一二三五六七九東あいうえおかきくけこさしすせそのんアイウエオカキクケコサシスセソロワン"
    ),
    "hangul": list("가나다라마바사아자차카타파하월화수목금토일상중하남녀예ㅇㅁㄱㄴ"),
    "other": list("ЖДФЯШЮЭЩБабвжอกขคงمعسΩΨΣπλμअआकख"),
    "signs": list("&@#%$€£¥₩₫?!§¶+=*"),
}
SHORT = "OK No Go On Off A1 B2 5% 12 24 99 100 3D 4K HD EN VI KO JA PM AM 1x 2x ID IP TV PC UI No. 5G 10 #1 @me 3/4 1:1 +1 -5 $5 はい 中文 网络 네 확인 無料 新着 完了".split()


def color(rng, l0, l1, s0=0, s1=90):
    return f"hsl({rng.randrange(360)} {rng.randint(s0, s1)}% {rng.randint(l0, l1)}%)"


def svg(rng, kind=None):
    pool = (MARKS if (kind or rng.random() < 0.22) else ICONS)[rng.choice(families)]
    text = rng.choice(pool).read_text(encoding="utf-8", errors="ignore")
    start = text.find("<svg")
    text = text[start:]
    head, rest = text[: text.index(">")], text[text.index(">") :]
    head = re.sub(r'\s(width|height|class|id)="[^"]*"', "", head)
    if " fill=" not in head:
        head += ' fill="currentColor"'
    return (
        (head + ' data-icon="1"' + rest)
        .replace("#212121", "currentColor")
        .replace("#000000", "currentColor")
        .replace("#000", "currentColor")
    )


def single(rng):
    kind = rng.choices(list(SINGLE), [5, 5, 4, 5, 3, 2, 2])[0]
    return rng.choice(SINGLE[kind])


def word(rng):
    return rng.choice(WORDS[rng.choices(list(WORDS), [6, 2, 2, 2, 2])[0]])


def sheet(rng, width, height):
    dark = rng.random() < 0.55
    back = color(rng, 3, 16, 0, 40) if dark else color(rng, 88, 100, 0, 50)
    ink = color(rng, 78, 100, 0, 30) if dark else color(rng, 3, 35, 0, 60)
    parts, x = [], 12
    while x < width - 120:
        column, y = rng.randint(120, 300), rng.randint(6, 30)
        size = rng.choice([11, 12, 13, 14, 15, 16, 18, 20, 24, 30])
        iconsize = round(size * rng.uniform(1.0, 1.75))
        gap = rng.randint(5, 30)
        pitch = round(max(iconsize, size * 1.3) * rng.uniform(1.15, 2.4))
        font = rng.choice(FONTS)
        weight = rng.choice([300, 400, 400, 500, 600, 700])
        kind = rng.choices(
            ["menu", "tools", "tabs", "keys", "grid", "list", "short", "trail", "lettered", "chips"],
            [7, 5, 3, 3, 3, 3, 2, 2, 3, 2],
        )[0]
        if kind == "tabs":
            pitch = round(iconsize + size * 1.3 + rng.randint(8, 30))
        tint = ink if rng.random() < 0.7 else color(rng, 45, 70, 40, 90)
        icon = lambda extra="": (
            f'<i style="width:{iconsize}px;height:{iconsize}px;color:{tint};{extra}">{svg(rng)}</i>'
        )
        dot = lambda: (
            f'<b class=dot style="background:{color(rng, 45, 60, 70, 95)}"></b>'
            if rng.random() < 0.15
            else ""
        )
        text = lambda s, extra="": f'<span style="{extra}">{html.escape(s)}</span>'
        rows = []
        room = height - y - 20
        lines = max(1, int(room / pitch * rng.uniform(0.4, 1)))
        for n in range(lines):
            if kind == "menu":
                rows.append(f'<p style="gap:{gap}px"><u>{icon()}{dot()}</u>{text(word(rng))}</p>')
            elif kind == "trail":
                rows.append(f'<p style="gap:{gap}px">{text(word(rng))}{icon()}</p>')
            elif kind == "tools":
                rows.append(
                    f'<p style="gap:{gap}px">'
                    + "".join(icon() for _ in range(max(1, column // (iconsize + gap))))
                    + "</p>"
                )
            elif kind == "tabs":
                rows.append(
                    f'<p style="gap:{gap + 10}px">'
                    + "".join(
                        f'<u style="display:grid;justify-items:center;gap:4px">{icon()}{text(word(rng), "font-size:.72em")}</u>'
                        for _ in range(2)
                    )
                    + "</p>"
                )
            elif kind in ("keys", "chips"):
                edge = (
                    f"border:1px solid {color(rng, 40, 60, 0, 20)};"
                    if rng.random() < 0.6
                    else f"background:{color(rng, 20, 32, 0, 60) if dark else color(rng, 75, 92, 0, 70)};"
                )
                box = f"{edge}border-radius:{rng.choice([0, 3, 6, 50])}{'%' if rng.random() < 0.2 else 'px'};display:inline-grid;place-items:center;width:{round(size * 2.1)}px;height:{round(size * 2)}px"
                rows.append(
                    f'<p style="gap:{gap}px">'
                    + "".join(
                        text(single(rng), box) if kind == "keys" or rng.random() < 0.5 else icon()
                        for _ in range(max(1, column // (size * 2 + gap)))
                    )
                    + "</p>"
                )
            elif kind == "grid":
                rows.append(
                    f'<p style="gap:{gap + 8}px">'
                    + "".join(
                        text(single(rng), f"width:{size}px;text-align:center")
                        for _ in range(max(1, column // (size + gap + 8)))
                    )
                    + "</p>"
                )
            elif kind == "list":
                rows.append(f'<p style="gap:{gap + 4}px">{text(str(n + 1))}{text(word(rng))}</p>')
            elif kind == "lettered":
                rows.append(f'<p style="gap:{gap + 4}px">{text(single(rng))}{text(word(rng))}</p>')
            else:
                rows.append(
                    f'<p style="gap:{gap + 8}px">'
                    + "".join(text(rng.choice(SHORT)) for _ in range(3))
                    + "</p>"
                )
        parts.append(
            f"<div style=\"left:{x}px;top:{y}px;font:{weight} {size}px '{font}';line-height:1.25\">"
            + "".join(f'<section style="height:{pitch}px">{row}</section>' for row in rows)
            + "</div>"
        )
        x += column + rng.randint(20, 70)
    return f"""<!doctype html><meta charset=utf-8><style>*{{margin:0}}body{{background:{back};color:{ink};width:{width}px;height:{height}px;overflow:hidden;position:relative}}
div{{position:absolute;white-space:nowrap}}section{{display:flex;align-items:center}}p{{display:flex;align-items:center}}i{{display:inline-block;flex:none;line-height:0}}i svg{{width:100%;height:100%;display:block}}u{{text-decoration:none;position:relative}}
.dot{{position:absolute;right:-3px;top:-3px;width:7px;height:7px;border-radius:50%}}</style>{"".join(parts)}"""


TRUTH = """() => { const icons=[], letters=[];
 for (const s of document.querySelectorAll('svg[data-icon]')) { let l=1e9,t=1e9,r=-1e9,b=-1e9;
   for (const e of s.querySelectorAll('path,circle,rect,line,polyline,polygon,ellipse')) { const c=getComputedStyle(e); if ((c.fill==='none'||c.fillOpacity==='0')&&c.stroke==='none') continue; const q=e.getBoundingClientRect(); if(!q.width&&!q.height) continue; l=Math.min(l,q.left);t=Math.min(t,q.top);r=Math.max(r,q.right);b=Math.max(b,q.bottom);}
   const e=document.elementFromPoint((l+r)/2,(t+b)/2); if (r>l && !(e&&e.closest('.cover'))) icons.push([l,t,r,b]); }
 const w=document.createTreeWalker(document.body,NodeFilter.SHOW_TEXT); for(let n;n=w.nextNode();){ if(n.parentElement.closest('svg,style')) continue; let i=0; for(const c of n.data){const g=document.createRange(); g.setStart(n,i); g.setEnd(n,i+c.length); i+=c.length; if(!c.trim()) continue; const q=g.getBoundingClientRect(); if(!q.width) continue; const e=document.elementFromPoint((q.left+q.right)/2,(q.top+q.bottom)/2); if(!e||e.closest('.cover')) continue; letters.push([c,q.left,q.top,q.right,q.bottom]);}}
 return {icons,letters}; }"""

out = LAB / "sheets" / split
out.mkdir(parents=True, exist_ok=True)


def render(make):
    with sync_playwright() as p:
        browser = p.chromium.launch()
        for index in range(first, first + count):
            rng = random.Random(f"{split}{index}")
            scale = rng.choice([1, 1, 1, 1.25, 1.5])
            width, height = rng.choice([(1600, 900), (1280, 1000), (1000, 1000), (420, 860)])
            page = browser.new_page(viewport={"width": width, "height": height}, device_scale_factor=scale)
            page.set_content(make(rng, width, height))
            truth = page.evaluate(TRUTH)
            quality = rng.choice([None, None, None, 92, 75])
            name = out / f"{index:04d}"
            image = page.screenshot(type="jpeg", quality=quality) if quality else page.screenshot()
            name.with_suffix(".img").write_bytes(image)
            name.with_suffix(".json").write_text(
                json.dumps({"scale": scale, **truth}, ensure_ascii=False), encoding="utf-8"
            )
            page.close()
        browser.close()


if __name__ == "__main__":
    render(sheet)
