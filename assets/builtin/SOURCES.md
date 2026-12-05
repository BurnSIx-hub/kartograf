# Откуда встроенные картинки

## Полы (27)

Собраны скриптом `tools/floors_cc0.py` из текстур [ambientCG](https://ambientcg.com) —
лицензия **CC0 1.0** (общественное достояние, указывать авторство не обязательно).

| Пол | Источник |
|---|---|
| ash | Ground036, затемнён |
| brick_floor | Bricks097 |
| cave_floor | Rock050 |
| cobblestone | PavingStones119 |
| dirt | Ground067 |
| dungeon_flagstones | PavingStones077, затемнён |
| dungeon_flagstones_moss | PavingStones077 и мох Moss002 |
| flagstones | PavingStones149 |
| forest_floor | ScatteredLeaves009 |
| grass_dry | Ground074 |
| grass_frost | Snow015 |
| grass_green | Grass004 |
| gravel | Gravel022 |
| ice | Ice001, перекрашен в голубой |
| lava | корка из Rock050, трещины нарисованы скриптом |
| marble | плитки, нарезанные из Marble012 |
| moss | Moss002 |
| mud | Ground044 |
| rocky_ground | Ground063 |
| sand | Ground097 |
| sandstone | Tiles143 |
| snow | Snow006 |
| stone_tiles | Tiles140 |
| swamp | Ground047 |
| water_deep, water_shallow | нарисованы скриптом целиком |
| wood_planks | Planks037A, осветлён |

## Стены, двери, косяки, окна

Собраны скриптом `tools/walls_cc0.py` из текстур ambientCG (CC0 1.0); полосы режет `tools/walls.py`,
перекраска — к средним цветам прежних стен.

| Стена | Источник |
|---|---|
| stone_blocks, ruined_blocks | Bricks064, затемнён, швы усилены |
| crenels, dwarven, drow | из stone_blocks (`crenels.py`, `races.py`) |
| sandstone | Bricks068 |
| brick | Bricks101 |
| fieldstone, ruined | Bricks078 |
| wood | Planks033A |
| metal | MetalPlates004 |
| thatch | ThatchedRoof001A, перекрашен в солому |
| cave | Rock028 |
| timber | Plaster001, балки из Planks036A |
| hedge | листья Leaf001, уложенные скриптом |
| palisade | торцы брёвен TreeEnd001–003 |
| cliff, ridge, ridge_dry, ridge_snow, under_cliff | нарисованы скриптом `tools/cliffs.py` целиком |

Двери, косяки и окна (`portals/`) — из полос wood, metal и stone_blocks (`tools/portals.py`).

## Предметы (53)

Собраны вручную в Blender (Cycles, вид строго сверху, 512 точек на клетку) и доведены под вид FA:
тёмная обводка, короткая тень, чуть больше насыщенности. Картинки FA служили только образцом, на модели
не натягивались.

- Модели [Poly Haven](https://polyhaven.com) — **CC0 1.0**: мебель (стулья, табурет, кресло, диван,
  столы, шкаф, сундук), бочка, ящик, валун, горшок с растением, уличный фонарь, оружие на стойках,
  фрукты на лавках, подсвечник; статуя — конь `horse_statue_01` на своей плите.
- Текстуры ambientCG (CC0 1.0): дерево, камень, мрамор, кора, ткань, металл.
- Своё целиком: кровати и покрывала, мешки, куст, дерево, пень, ящик с цветами, костёр и огонь,
  жаровня, котёл, наковальня, алтарь, колонна, обломки, колодец, фонтан, лавки, телега, доска объявлений,
  колодки, стойка бара, мостик, скамья, книжный шкаф, камин, стойки для оружия, ступени.
- Узоры ковров `rug` и `rug_round` нарисованы скриптом, плетение — Fabric019.
- `stairs_shade` — простой градиент, оставлен прежним.

## Крыши

Крыши (`roofs/`) рисует скрипт `tools/roofs.py`.

## Наборов в программе нет

Наборы (мосты, кусты, деревья, земля, болото, sci-fi, стимпанк, киберпанк) были из картинок
генератора и 05.12.2026 убраны без замены. Картограф читает их только из своей папки:
`own/sets/<набор>/<вид>/<файл>` рядом с программой, ключи карт — `set:<набор>/…`.
Генератор «Киберпанк» без набора в своей папке спрятан.
