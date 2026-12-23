"""One palette material for every opaque, unlit surface of the starter ship: the colour goes into the
mesh (glTF COLOR_0), so a static mesh or a moving part is one draw. Glass, lamps, glows and power
bands keep their own materials, because the game lights or blends them. Shared by hull.py,
interior.py, mechanisms.py, reactor.py and controls.py.
"""
import bpy

NAME = 'starter_palette'
ATTR = 'Col'
# Materials the game lights that are dark at rest, so their emission does not give them away.
LIT_BY_GAME = ('starter_reactor_beacon', 'starter_reactor_vent')


def _bsdf(m):
    return m.node_tree.nodes.get('Principled BSDF')


def keeps(m):
    """Does this material stay its own draw?"""
    p = _bsdf(m)
    if m.name.startswith('lamp') or m.name.split('.')[0] in LIT_BY_GAME or 'glass' in m.name:
        return True
    if p.inputs['Alpha'].default_value < 0.999:
        return True
    return p.inputs['Emission Strength'].default_value > 0 and max(p.inputs['Emission Color'].default_value[:3]) > 0


def material():
    m = bpy.data.materials.get(NAME)
    if m:
        return m
    m = bpy.data.materials.new(NAME)
    m.use_nodes = True
    p = _bsdf(m)
    p.inputs['Roughness'].default_value = 0.6
    p.inputs['Metallic'].default_value = 0.1
    a = m.node_tree.nodes.new('ShaderNodeVertexColor')
    a.layer_name = ATTR
    m.node_tree.links.new(a.outputs['Color'], p.inputs['Base Color'])
    return m


def bake(objs):
    """Fold every material that may be folded into the palette material, in place."""
    for o in objs:
        if o.type != 'MESH' or not o.data.materials:
            continue
        me = o.data
        old = list(me.materials)
        if all(keeps(m) for m in old):
            continue
        slots = [material()] + [m for m in old if keeps(m)]
        index = [p.material_index for p in me.polygons]
        layer = me.color_attributes.new(ATTR, 'FLOAT_COLOR', 'CORNER')
        for poly, i in zip(me.polygons, index):
            m = old[i]
            # The palette holds linear colour, as the Base Color input does. White under own materials.
            c = (1.0, 1.0, 1.0, 1.0) if keeps(m) else tuple(_bsdf(m).inputs['Base Color'].default_value)
            for k in poly.loop_indices:
                layer.data[k].color = c
        me.materials.clear()
        for m in slots:
            me.materials.append(m)
        for poly, i in zip(me.polygons, index):
            poly.material_index = slots.index(old[i]) if keeps(old[i]) else 0
        me.color_attributes.active_color = me.color_attributes[ATTR]


def export(objs, path):
    """Bake and write the objects (empties too) as one .glb."""
    bake(objs)
    bpy.ops.object.select_all(action='DESELECT')
    for o in objs:
        o.select_set(True)
    bpy.ops.export_scene.gltf(filepath=str(path), export_format='GLB', use_selection=True, export_apply=True,
                              export_yup=True, export_cameras=False, export_lights=False, export_extras=False,
                              export_vertex_color='MATERIAL')
    print('wrote', path)
    return path
