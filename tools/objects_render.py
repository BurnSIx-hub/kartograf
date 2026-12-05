"""СПРАВОЧНЫЙ, не рабочий путь. Безголовая сборка предметов этим скриптом отброшена
(вышло плохо); встроенные предметы 32e46ec сделаны вручную в живом Blender через MCP.
Оставлен как образец: камера и свет для съёмки строго сверху, Cycles на видеокарте.

Снимок предметов сверху в Blender — для `objects_cc0.py`, сам по себе не запускается.

    blender -b --factory-startup -P tools/objects_render.py -- задания.json

Задание: {"name", "out", "canvas": [клеток по x, по y], "fit": [клеток], "parts": [...], "px"}.
Часть — модель {"file": .gltf, "only"/"hide": [части имён узлов], "fit": [x, y] клеток} или
простая форма {"prim": box|cyl|sphere|cone|torus, "size": [x, y, z] клеток, "tex": картинка,
"uv": клеток на повтор, "color": [r, g, b] 0..1, "mul": яркость, "emit": свечение, "rough"}.
Общее у частей: "at": [x, y] клетки от центра (y вниз), "z": высота низа, "on": номер части,
на верх которой поставить, "rot": градусы вокруг вертикали, "tilt": [по x, по y] градусы.
Модель вписывается в свой "fit" (или в fit задания) по виду сверху с сохранением пропорций. Камера ортографическая строго сверху; солнце с северо-запада, как
у прежних картинок; тень ложится на прозрачный «ловец теней» и попадает в альфу.
"""
import json, math, sys
import bpy
from mathutils import Euler, Vector

jobs = json.load(open(sys.argv[sys.argv.index("--") + 1], encoding="utf-8"))
CELL = 1.524  # метров в клетке (5 футов)


def reset():
    bpy.ops.wm.read_factory_settings(use_empty=True)
    sc = bpy.context.scene
    sc.render.engine = "CYCLES"
    sc.cycles.samples = 96
    sc.cycles.use_denoising = True
    # Только видеокарта: процессор в список устройств не входит, шумодав тоже на видеокарте,
    # процессору — не больше 4 потоков (подготовка сцены). Нет видеокарты — стоп, без тихого
    # перехода на процессор: 2026-12-05 рендер на всех ядрах уронил ПК.
    prefs = bpy.context.preferences.addons["cycles"].preferences
    prefs.compute_device_type = "HIP"
    prefs.get_devices()
    # Встроенная графика (Radeon(TM) Graphics) живёт на кристалле процессора — тоже не берём.
    gpus = [d for d in prefs.devices if d.type != "CPU" and "(TM) Graphics" not in d.name]
    for d in prefs.devices:
        d.use = d in gpus
    if not gpus:
        sys.exit("видеокарта для Cycles не найдена: " + ", ".join(f"{d.name} ({d.type})" for d in prefs.devices))
    sc.cycles.device = "GPU"
    sc.cycles.denoising_use_gpu = True
    sc.render.threads_mode = "FIXED"
    sc.render.threads = 4
    print("рендер на:", ", ".join(d.name for d in gpus), "| потоков ЦП:", sc.render.threads, flush=True)
    sc.render.film_transparent = True
    sc.render.image_settings.file_format = "PNG"
    sc.render.image_settings.color_mode = "RGBA"
    sc.view_settings.view_transform = "Standard"
    world = bpy.data.worlds.new("w")
    sc.world = world
    world.use_nodes = True
    world.node_tree.nodes["Background"].inputs[1].default_value = 1.0
    return sc


def material(p):
    m = bpy.data.materials.new("m")
    m.use_nodes = True
    nt = m.node_tree
    bsdf = nt.nodes["Principled BSDF"]
    bsdf.inputs["Roughness"].default_value = p.get("rough", 0.8)
    if "spec" in p:
        bsdf.inputs["Specular IOR Level"].default_value = p["spec"]
    if "metal" in p:
        bsdf.inputs["Metallic"].default_value = p["metal"]
    col = None
    if p.get("tex"):
        img = nt.nodes.new("ShaderNodeTexImage")
        img.image = bpy.data.images.load(p["tex"])
        img.projection = "BOX"
        img.projection_blend = 0.3
        tc = nt.nodes.new("ShaderNodeTexCoord")
        mp = nt.nodes.new("ShaderNodeMapping")
        if p.get("stretch"):
            # одна картинка на всю форму (ковёр, тент, срез бревна)
            sx, sy, sz = [max(v * CELL, 1e-3) for v in p["size"]]
            mp.inputs["Scale"].default_value = (1 / sx, 1 / sy, 1 / sz)
            mp.inputs["Location"].default_value = (0.5, 0.5, 0)
            img.projection = "FLAT"
        else:
            mp.inputs["Scale"].default_value = (1 / (p.get("uv", 1.0) * CELL),) * 3
        nt.links.new(tc.outputs["Object"], mp.inputs["Vector"])
        nt.links.new(mp.outputs["Vector"], img.inputs["Vector"])
        col = img.outputs["Color"]
        if p.get("alpha"):
            # картинка с прозрачностью (пламя): края растворяются
            nt.links.new(img.outputs["Alpha"], bsdf.inputs["Alpha"])
            img.image.alpha_mode = "STRAIGHT"
    mul = p.get("mul", 1.0)
    tint = p.get("color", [1, 1, 1] if col else [0.5, 0.5, 0.5])
    mix = nt.nodes.new("ShaderNodeMix")
    mix.data_type = "RGBA"
    mix.blend_type = "MULTIPLY"
    mix.inputs[0].default_value = 1.0  # Factor_Float (по имени "Factor" находится векторный)
    mix.inputs[7].default_value = (*[c * mul for c in tint], 1)
    if col:
        nt.links.new(col, mix.inputs[6])
    else:
        mix.inputs[6].default_value = (1, 1, 1, 1)
    nt.links.new(mix.outputs[2], bsdf.inputs["Base Color"])
    if p.get("emit"):
        nt.links.new(mix.outputs[2], bsdf.inputs["Emission Color"])
        bsdf.inputs["Emission Strength"].default_value = p["emit"]
    return m


def prim(p):
    sx, sy, sz = [v * CELL for v in p["size"]]
    kind = p["prim"]
    if kind == "root":
        # корень: кривая по точкам [x, y, z] (клетки, y вниз) с толщиной, сходящей на нет
        cu = bpy.data.curves.new("root", "CURVE")
        cu.dimensions = "3D"
        cu.bevel_depth = p["size"][0] * CELL / 2
        cu.bevel_resolution = 4
        sp = cu.splines.new("NURBS")
        pts = p["points"]
        sp.points.add(len(pts) - 1)
        for i, (x, y, z) in enumerate(pts):
            sp.points[i].co = (x * CELL, -y * CELL, z * CELL, 1)
            sp.points[i].radius = 1 - 0.92 * i / (len(pts) - 1)
        sp.use_endpoint_u = True
        sp.order_u = 3
        o = bpy.data.objects.new("root", cu)
        bpy.context.scene.collection.objects.link(o)
        bpy.context.view_layer.objects.active = o
        o.select_set(True)
        bpy.ops.object.convert(target="MESH")
        o = bpy.context.active_object
        o.data.materials.append(material(p))
        root = bpy.data.objects.new("part", None)
        bpy.context.scene.collection.objects.link(root)
        o.parent = root
        return root, [o]
    if kind in ("box", "pillow"):
        bpy.ops.mesh.primitive_cube_add(size=1)
    elif kind == "cyl":
        bpy.ops.mesh.primitive_cylinder_add(vertices=64, radius=0.5, depth=1)
    elif kind == "sphere":
        bpy.ops.mesh.primitive_uv_sphere_add(segments=48, ring_count=24, radius=0.5)
        bpy.ops.object.shade_smooth()
    elif kind == "cone":
        bpy.ops.mesh.primitive_cone_add(vertices=48, radius1=0.5, depth=1)
    elif kind == "torus":
        bpy.ops.mesh.primitive_torus_add(major_radius=0.5 - p.get("thick", 0.1) / 2, minor_radius=p.get("thick", 0.1) / 2,
                                         major_segments=64, minor_segments=16)
        bpy.ops.object.shade_smooth()
    o = bpy.context.active_object
    o.scale = (sx, sy, sz)
    bpy.ops.object.transform_apply(scale=True)
    o.data.materials.append(material(p))
    if kind == "pillow":
        # мешок, подушка: скруглённый ящик, к горловине сужается
        bv = o.modifiers.new("bevel", "BEVEL")
        bv.width = min(sx, sy, sz) * p.get("round", 0.42)
        bv.segments = 5
        o.modifiers.new("round", "SUBSURF").levels = 1
        o.modifiers["round"].render_levels = 1
        if p.get("taper"):
            t = o.modifiers.new("taper", "SIMPLE_DEFORM")
            t.deform_method = "TAPER"
            t.deform_axis = "X"
            t.factor = p["taper"]
        bpy.context.view_layer.objects.active = o
        for m in list(o.modifiers):
            bpy.ops.object.modifier_apply(modifier=m.name)
        bpy.ops.object.shade_smooth()
    if p.get("wrinkle"):
        # складки ткани: мелкое деление и смещение шумом
        sub = o.modifiers.new("sub", "SUBSURF")
        sub.levels = sub.render_levels = 3
        tx = bpy.data.textures.new("w", "CLOUDS")
        tx.noise_scale = p.get("wscale", 0.12)
        d = o.modifiers.new("disp", "DISPLACE")
        d.texture = tx
        d.strength = p["wrinkle"] * CELL
        d.mid_level = 0.5
    if p.get("cut"):
        # половина формы (лук — половина кольца): срез по x
        bpy.ops.mesh.primitive_cube_add(size=1)
        c = bpy.context.active_object
        c.scale = (sx, sy * 2, sz * 4)
        c.location.x = sx / 2 if p["cut"] == "right" else -sx / 2
        c.hide_render = True
        mod = o.modifiers.new("cut", "BOOLEAN")
        mod.operation = "DIFFERENCE"
        mod.object = c
        bpy.context.view_layer.objects.active = o
        bpy.ops.object.modifier_apply(modifier="cut")
        bpy.data.objects.remove(c)
    root = bpy.data.objects.new("part", None)
    bpy.context.scene.collection.objects.link(root)
    o.parent = root
    return root, [o]


def import_part(p):
    if "prim" in p:
        return prim(p)
    before = set(bpy.data.objects)
    bpy.ops.import_scene.gltf(filepath=p["file"])
    new = [o for o in bpy.data.objects if o not in before]
    root = bpy.data.objects.new("part", None)
    bpy.context.scene.collection.objects.link(root)
    for o in new:
        if o.parent is None:
            o.parent = root
    for o in new:
        name = o.name.lower()
        if any(h.lower() in name for h in p.get("hide", [])):
            o.hide_render = True
        if p.get("only") and o.type == "MESH" and not any(h.lower() in name for h in p["only"]):
            o.hide_render = True
    if "sat" in p or "val" in p:
        # перекраска модели: насыщенность и яркость поверх её текстур
        done = set()
        for o in new:
            for slot in getattr(o, "material_slots", []):
                m = slot.material
                if not m or not m.use_nodes or m.name in done:
                    continue
                done.add(m.name)
                nt = m.node_tree
                for b in [n for n in nt.nodes if n.type == "BSDF_PRINCIPLED"]:
                    inp = b.inputs["Base Color"]
                    if not inp.links:
                        continue
                    src = inp.links[0].from_socket
                    hs = nt.nodes.new("ShaderNodeHueSaturation")
                    hs.inputs["Saturation"].default_value = p.get("sat", 1.0)
                    hs.inputs["Value"].default_value = p.get("val", 1.0)
                    nt.links.new(src, hs.inputs["Color"])
                    nt.links.new(hs.outputs["Color"], inp)
    return root, [o for o in new if o.type == "MESH" and not o.hide_render]


def bounds(meshes):
    bpy.context.view_layer.update()
    pts = [o.matrix_world @ Vector(c) for o in meshes for c in o.bound_box]
    lo = Vector((min(p.x for p in pts), min(p.y for p in pts), min(p.z for p in pts)))
    hi = Vector((max(p.x for p in pts), max(p.y for p in pts), max(p.z for p in pts)))
    return lo, hi


for job in jobs:
    sc = reset()
    px = job.get("px", 512)
    cw, ch = job["canvas"]
    parts = []
    for p in job["parts"]:
        root, meshes = import_part(p)
        tx, ty = p.get("tilt", [0, 0])
        rz = -p.get("rot", 0)
        if p.get("lay"):
            # длинный предмет (оружие) — положить плашмя: длинной стороной вдоль y,
            # самой тонкой — вверх (лезвие топора видно сверху, а не ребром)
            lo, hi = bounds(meshes)
            d = hi - lo
            best = None
            for ax in (0, 90, 180, 270):
                for ay in (0, 90, 180, 270):
                    m = Euler((math.radians(ax), math.radians(ay), 0)).to_matrix()
                    e = [abs(m[i][0]) * d.x + abs(m[i][1]) * d.y + abs(m[i][2]) * d.z for i in range(3)]
                    score = (e[1] >= max(e[0], e[2]) - 1e-6) * 2 + (e[2] <= e[0] + 1e-6)
                    if best is None or score > best[0]:
                        best = (score, ax, ay, e)
            _, ax, ay, e = best
            tx, ty = tx + ax, ty + ay
        root.rotation_euler = (math.radians(tx), math.radians(ty), math.radians(rz))
        if "prim" not in p:
            bpy.context.view_layer.update()
            lo, hi = bounds(meshes)
            fw, fh = p.get("fit", job["fit"])
            k = min(fw * CELL / (hi.x - lo.x), fh * CELL / (hi.y - lo.y)) * p.get("scale", 1)
            root.scale = (k,) * 3
        bpy.context.view_layer.update()
        lo, hi = bounds(meshes)
        if p.get("abs"):
            # точки части уже в координатах сцены (корни)
            parts.append((p, root, meshes))
            continue
        ax, ay = p.get("at", [0, 0])
        base = p.get("z", 0) * CELL
        if "on" in p:
            base += bounds(parts[p["on"]][2])[1].z
        root.location.x += ax * CELL - (lo.x + hi.x) / 2
        root.location.y += -ay * CELL - (lo.y + hi.y) / 2
        root.location.z += base - lo.z
        parts.append((p, root, meshes))
    bpy.context.view_layer.update()
    top = max(bounds(m)[1].z for _, _, m in parts)

    # Тень на полу — только по просьбе задания: обычно её рисует objects_cc0.py короткой,
    # как у ассетов Forgotten Adventures.
    if job.get("shadow"):
        bpy.ops.mesh.primitive_plane_add(size=max(cw, ch) * CELL * 3)
        bpy.context.active_object.is_shadow_catcher = True
    # Контурные линии внутри предмета (силуэт, рёбра) — тушью, как у FA.
    if job.get("lines", 2.5):
        sc.render.use_freestyle = True
        sc.render.line_thickness_mode = "ABSOLUTE"
        sc.render.line_thickness = job.get("lines", 2.5) * job.get("px", 512) / 512
        fs = sc.view_layers[0].freestyle_settings
        ls = fs.linesets[0] if fs.linesets else fs.linesets.new("ink")
        ls.select_by_visibility = True
        ls.select_silhouette = ls.select_border = ls.select_crease = True
        fs.crease_angle = math.radians(job.get("crease", 120))
        if ls.linestyle is None:
            ls.linestyle = bpy.data.linestyles.new("ink")
        ls.linestyle.color = (0.06, 0.05, 0.04)
        ls.linestyle.alpha = 0.85

    sun = bpy.data.lights.new("sun", "SUN")
    sun.energy = job.get("sun", 3.2)
    sun.angle = math.radians(job.get("soft", 20))
    so = bpy.data.objects.new("sun", sun)
    sc.collection.objects.link(so)
    # с северо-запада сверху: тень вправо-вниз
    so.rotation_euler = (math.radians(job.get("tilt", 24)), 0, math.radians(-135))

    cam = bpy.data.cameras.new("cam")
    cam.type = "ORTHO"
    cam.ortho_scale = max(cw, ch) * CELL
    co = bpy.data.objects.new("cam", cam)
    sc.collection.objects.link(co)
    co.location = (0, 0, top + 20)
    cam.clip_end = top + 40
    sc.camera = co
    sc.render.resolution_x = round(cw * px)
    sc.render.resolution_y = round(ch * px)
    sc.render.filepath = job["out"]
    bpy.ops.render.render(write_still=True)
    print("снят", job["name"], flush=True)
