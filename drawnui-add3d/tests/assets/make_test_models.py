"""Makes the add3d test models in this folder (run from anywhere: python make_test_models.py).

snake100.glb: a tube on a chain of 100 joints that waves along its length. The first 64 rings are
green, the rest orange: a renderer that moves fewer joints leaves the orange tail straight and torn
off. Its animation is named as the gallery's boss idle, so it can stand in for dragon.glb.

gift_unlit.glb: the gallery's gift.glb with KHR_materials_unlit on every material: flat, no shading.
"""
import json, math, os, struct

HERE = os.path.dirname(os.path.abspath(__file__))
JOINTS, SEG, RING, RADIUS, KEYS = 100, 0.1, 8, 0.12, 25


def glb(doc, blob):
    blob += b"\0" * (-len(blob) % 4)
    text = json.dumps(doc, separators=(",", ":")).encode()
    text += b" " * (-len(text) % 4)
    total = 12 + 8 + len(text) + 8 + len(blob)
    return struct.pack("<III", 0x46546C67, 2, total) + struct.pack("<II", len(text), 0x4E4F534A) + text + struct.pack("<II", len(blob), 0x004E4942) + blob


def snake():
    blob, views, accessors = bytearray(), [], []

    def add(data, count, kind, comp=5126, target=None, minmax=None):
        blob.extend(b"\0" * (-len(blob) % 4))
        view = {"buffer": 0, "byteOffset": len(blob), "byteLength": len(data)}
        if target:
            view["target"] = target
        blob.extend(data)
        views.append(view)
        acc = {"bufferView": len(views) - 1, "componentType": comp, "count": count, "type": kind}
        if minmax:
            acc["min"], acc["max"] = minmax
        accessors.append(acc)
        return len(accessors) - 1

    prims = []
    for part, (first, last) in enumerate(((0, 64), (64, JOINTS))):
        pos, nor, jo, we, idx = [], [], [], [], []
        for j in range(first, last):
            for k in range(2):  # a ring at each end of the joint's segment, both on that joint
                x = (j + k * 0.98) * SEG
                for r in range(RING):
                    a = 2 * math.pi * r / RING
                    pos += [x, RADIUS * math.cos(a), RADIUS * math.sin(a)]
                    nor += [0.0, math.cos(a), math.sin(a)]
                    jo += [j, 0, 0, 0]
                    we += [1.0, 0.0, 0.0, 0.0]
            base = (j - first) * 2 * RING
            for r in range(RING):
                a, b = base + r, base + (r + 1) % RING
                c, d = a + RING, b + RING
                idx += [a, c, b, b, c, d]
        n = len(pos) // 3
        xs = pos[0::3]
        p = add(struct.pack(f"<{len(pos)}f", *pos), n, "VEC3", target=34962, minmax=([min(xs), -RADIUS, -RADIUS], [max(xs), RADIUS, RADIUS]))
        q = add(struct.pack(f"<{len(nor)}f", *nor), n, "VEC3", target=34962)
        jj = add(struct.pack(f"<{len(jo)}H", *jo), n, "VEC4", comp=5123, target=34962)
        w = add(struct.pack(f"<{len(we)}f", *we), n, "VEC4", target=34962)
        i = add(struct.pack(f"<{len(idx)}H", *idx), len(idx), "SCALAR", comp=5123, target=34963)
        prims.append({"attributes": {"POSITION": p, "NORMAL": q, "JOINTS_0": jj, "WEIGHTS_0": w}, "indices": i, "material": part})

    ibm = []
    for j in range(JOINTS):
        ibm += [1, 0, 0, 0, 0, 1, 0, 0, 0, 0, 1, 0, -j * SEG, 0, 0, 1]
    ibm_acc = add(struct.pack(f"<{len(ibm)}f", *ibm), JOINTS, "MAT4")

    times = [i / (KEYS - 1) * 2.0 for i in range(KEYS)]
    t_acc = add(struct.pack(f"<{KEYS}f", *times), KEYS, "SCALAR", minmax=([0.0], [2.0]))
    channels, samplers = [], []
    for j in range(1, JOINTS):
        rot = []
        for t in times:
            angle = 0.09 * math.sin(math.pi * t + j * 0.25)  # a wave down the chain, about +Z
            rot += [0.0, 0.0, math.sin(angle / 2), math.cos(angle / 2)]
        r_acc = add(struct.pack(f"<{len(rot)}f", *rot), KEYS, "VEC4")
        samplers.append({"input": t_acc, "output": r_acc, "interpolation": "LINEAR"})
        channels.append({"sampler": len(samplers) - 1, "target": {"node": 1 + j, "path": "rotation"}})

    nodes = [{"name": "snake", "mesh": 0, "skin": 0}]
    for j in range(JOINTS):
        node = {"name": f"joint{j}", "translation": [0.0 if j == 0 else SEG, 0.0, 0.0]}
        if j + 1 < JOINTS:
            node["children"] = [2 + j]
        nodes.append(node)
    doc = {
        "asset": {"version": "2.0", "generator": "drawnui-add3d make_test_models.py"},
        "scene": 0,
        "scenes": [{"name": "snake100", "nodes": [0, 1]}],
        "nodes": nodes,
        "meshes": [{"primitives": prims}],
        "materials": [
            {"name": "joints 0-63", "pbrMetallicRoughness": {"baseColorFactor": [0.2, 0.75, 0.3, 1], "metallicFactor": 0, "roughnessFactor": 0.6}},
            {"name": "joints 64-99", "pbrMetallicRoughness": {"baseColorFactor": [1.0, 0.5, 0.1, 1], "metallicFactor": 0, "roughnessFactor": 0.6}},
        ],
        "skins": [{"name": "chain", "joints": list(range(1, 1 + JOINTS)), "inverseBindMatrices": ibm_acc, "skeleton": 1}],
        "animations": [{"name": "CharacterArmature|Flying_Idle", "channels": channels, "samplers": samplers}],
        "buffers": [{"byteLength": len(blob) + (-len(blob) % 4)}],
        "bufferViews": views,
        "accessors": accessors,
    }
    return glb(doc, bytes(blob))


def gift_unlit():
    src = os.path.join(HERE, "..", "..", "..", "examples", "gallery3d", "assets", "gift.glb")
    data = open(src, "rb").read()
    n = struct.unpack("<I", data[12:16])[0]
    doc = json.loads(data[20:20 + n])
    rest = data[20 + n:]
    for m in doc.get("materials", []):
        m.setdefault("extensions", {})["KHR_materials_unlit"] = {}
    doc["extensionsUsed"] = sorted(set(doc.get("extensionsUsed", [])) | {"KHR_materials_unlit"})
    blob_len = struct.unpack("<I", rest[:4])[0]
    return glb(doc, rest[8:8 + blob_len])


open(os.path.join(HERE, "snake100.glb"), "wb").write(snake())
open(os.path.join(HERE, "gift_unlit.glb"), "wb").write(gift_unlit())
print("snake100.glb, gift_unlit.glb")
