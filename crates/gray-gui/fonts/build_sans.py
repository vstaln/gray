import sys
from concurrent.futures import ProcessPoolExecutor
from pathlib import Path

HERE = Path(__file__).resolve().parent
sys.path.insert(0, str(HERE))

from gray_type import Builder, write_licence
from shape import Facet

SOURCE = HERE / "base/Commissioner/Commissioner-VariableFont_FLAR,VOLM,slnt,wght.ttf"
FILL = HERE / "base/Inter/Inter-VariableFont_opsz,wght.ttf"
NOTICES = [
    "Copyright 2019 The Commissioner Project Authors (https://github.com/kosbarts/Commissioner).",
    "Copyright 2020 The Inter Project Authors (https://github.com/rsms/inter).",
]
MASTERS = {"Regular": (415, 174, 400), "Medium": (505, 210, 500), "SemiBold": (595, 248, 600), "Bold": (690, 288, 700)}
WANTED = set(map(int, (HERE / "coverage-sans.txt").read_text().split()))


def build(style):
    weight, stem, fill = MASTERS[style]
    font = Builder(SOURCE, {"wght": weight}, stem, 0.98, Facet(stem), Facet(stem, cut=0.2, thick=1.12), 1.34, 1.22, 10)
    font.narrow("0", 0.91)
    font.cut_counters()
    for char in "eæœ":
        font.slant_bar(char)
    font.tail_l()
    font.blade_t()
    font.settle()
    font.marks()
    font.bear(",;", 90, 90)
    font.bear(".:", 100, 100)
    font.figures()
    made = font.compose(WANTED, HERE / f"work/compose-sans-{style}.ttf")
    filled = font.borrow(FILL, {"wght": fill, "opsz": 14}, WANTED)
    font.underline(0x20C0, "C")
    font.bullet()
    font.lower_accents()
    font.finish("Gray Sans", style, HERE / f"out/GraySans-{style}.ttf", NOTICES)
    return style, "composed", len(made), "borrowed", len(filled), "missing", sorted(WANTED - set(font.cmap))


if __name__ == "__main__":
    for folder in ("work", "out"):
        (HERE / folder).mkdir(exist_ok=True)
    write_licence(HERE / "base/Commissioner/OFL.txt", HERE / "out/GraySans-OFL.txt", "Gray Sans", NOTICES)
    with ProcessPoolExecutor(3) as pool:
        for line in pool.map(build, sys.argv[1:] or MASTERS):
            print(*line)
