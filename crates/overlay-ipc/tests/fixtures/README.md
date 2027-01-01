# Test fonts

`latin-and-cjk-subset.ttc` is a font collection for the renderer's fallback tests:

- face 0: the bundled `assets/NotoSans-Medium-subset.ttf` (Latin, Greek, Cyrillic)
- face 1: Noto Sans CJK SC Medium, subset to the characters 中文名字小明日本語한국어

Both fonts are licensed under the SIL Open Font License 1.1 (see `assets/OFL.txt`;
Noto Sans CJK: Copyright 2014-2021 Adobe). Built with fontTools:

```sh
pyftsubset NotoSansCJK-Medium.ttc --font-number=2 --text="中文名字小明日本語한국어" \
  --no-hinting --layout-features='' --output-file=cjk.otf
python3 -c "from fontTools.ttLib import TTFont; from fontTools.ttLib.ttCollection import TTCollection; \
c = TTCollection(); c.fonts = [TTFont('../../assets/NotoSans-Medium-subset.ttf'), TTFont('cjk.otf')]; \
c.save('latin-and-cjk-subset.ttc')"
```
