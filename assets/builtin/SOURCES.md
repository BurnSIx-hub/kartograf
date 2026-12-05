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

## Ещё не заменено

Предметы (`objects/`) и наборы `assets/sets/` сделаны из картинок генератора; их замена — следующие этапы.
Крыши (`roofs/`) рисует скрипт `tools/roofs.py`.
