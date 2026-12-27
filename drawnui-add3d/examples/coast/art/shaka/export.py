"""Export evaluated Blender meshes. Run blender -b Shaka.blend -P export.py."""
from pathlib import Path
import struct
import bpy

root = Path(bpy.data.filepath).parent
wheel = Path(bpy.data.filepath).stem == 'Wheel'
scale = 50000 if wheel else 100000
deps = bpy.context.evaluated_depsgraph_get()
data = bytearray()
for source in sorted(bpy.context.scene.objects, key=lambda obj: obj.name):
    if source.type != 'MESH' or source.hide_render:
        continue
    # Keep editable subdivision in master. Simplify evaluated surfaces only
    # for runtime export, protecting crisp silhouettes of both light pipes.
    if len(source.modifiers) and source.active_material['batch'] != 4:
        decimate = source.modifiers.new("Runtime budget", 'DECIMATE')
        decimate.ratio = 0.28 if source.active_material['batch'] != 3 else 0.36
        bpy.context.view_layer.update()
    obj = source.evaluated_get(deps)
    mesh = obj.to_mesh()
    mesh.transform(obj.matrix_world)
    mesh.calc_loop_triangles()
    for idx, mat in enumerate(mesh.materials):
        slot = mat['batch']
        if slot == 4:  # Bumper reference
            continue
        fixed = wheel and any(c.name.startswith('05 |') for c in source.users_collection)
        if fixed or (not wheel and slot == 2 and source.get('low_beam', False)):
            slot |= 0x80
        rgb = [round(c**(1/2.2)*255) for c in mat.diffuse_color[:3]]
        verts = {}
        indices = []
        for triangle in mesh.loop_triangles:
            if triangle.material_index != idx or triangle.area < 1e-11:
                continue
            for loop in triangle.loops:
                x,y,z = mesh.vertices[mesh.loops[loop].vertex_index].co
                a,b,c = mesh.corner_normals[loop].vector
                packed = struct.pack('<6h',*(round(v*scale) for v in (x,z,-y)),
                                     *(round(v*32767) for v in (a,c,-b)))
                indices.append(verts.setdefault(packed, len(verts)))
        if indices:
            data.extend(struct.pack('<4BHH',slot,*rgb,len(verts),len(indices)))
            data.extend(b''.join(verts))
            data.extend(struct.pack('<%dH'%len(indices),*indices))
            print(source.name,len(verts),len(indices)//3)
    obj.to_mesh_clear()
    if source.modifiers.get("Runtime budget"):
        source.modifiers.remove(decimate)
assert data
(root/('wheel.mesh' if wheel else 'lamp.mesh')).write_bytes(data)
