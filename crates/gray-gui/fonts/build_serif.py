import sys
from concurrent.futures import ProcessPoolExecutor
from pathlib import Path

HERE = Path(__file__).resolve().parent
sys.path.insert(0, str(HERE))

from gray_type import Builder, write_licence
from shape import Facet

SOURCE = HERE / "base/Piazzolla/Piazzolla-VariableFont_opsz,wght.ttf"
FILL = HERE / "base/SourceSerif4/SourceSerif4-VariableFont_opsz,wght.ttf"
SYMBOLS = HERE / "base/Inter/Inter-VariableFont_opsz,wght.ttf"
NOTICES = [
    "Copyright 2018 The Piazzolla Project Authors (https://github.com/huertatipografica/piazzolla).",
    "Copyright 2014 - 2021 Adobe Systems Incorporated (http://www.adobe.com/), with Reserved Font Name 'Source'.",
    "Copyright 2020 The Inter Project Authors (https://github.com/rsms/inter).",
]
MASTERS = {"Regular": (525, 184, 400), "Medium": (640, 222, 500), "SemiBold": (760, 263, 600), "Bold": (890, 307, 700)}
WANTED = set(map(int, (HERE / "coverage-serif.txt").read_text().split()))


def build(style):
    weight, stem, fill = MASTERS[style]
    font = Builder(SOURCE, {"wght": weight, "opsz": 8}, stem, 1.0, Facet(stem), Facet(stem, cut=0.2, thick=1.12), 1.42, 1.18, 6)
    font.narrow("0", 0.91)
    font.cut_counters()
    for char in "eæœ":
        font.slant_bar(char)
    font.settle()
    font.marks()
    font.bear(",;", 100, 110)
    font.bear(".:", 130, 130)
    font.bear("?!", 120, 90)
    font.tighten("0123456789", 35)
    font.tighten("vwxyk", -24 if style in ("SemiBold", "Bold") else -14)
    font.figures()
    made = font.compose(WANTED, HERE / f"work/compose-serif-{style}.ttf")
    filled = font.borrow(SYMBOLS, {"wght": fill, "opsz": 14}, WANTED & {0x2318, 0x21E7, 0x2325, 0x21A9})
    filled += font.borrow(FILL, {"wght": fill, "opsz": 14}, WANTED)
    font.encode(0x2011, font.name("-"))
    font.bullet()
    font.lower_accents()
    font.finish("Gray Serif", style, HERE / f"out/GraySerif-{style}.ttf", NOTICES)
    return style, "composed", len(made), "borrowed", len(filled), "missing", sorted(WANTED - set(font.cmap))


if __name__ == "__main__":
    for folder in ("work", "out"):
        (HERE / folder).mkdir(exist_ok=True)
    write_licence(HERE / "base/Piazzolla/OFL.txt", HERE / "out/GraySerif-OFL.txt", "Gray Serif", NOTICES)
    with ProcessPoolExecutor(3) as pool:
        for line in pool.map(build, sys.argv[1:] or MASTERS):
            print(*line)
