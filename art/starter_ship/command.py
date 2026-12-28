"""Playable watch chair. Run blender -b -P art/starter_ship/command.py."""
import math
from pathlib import Path

import bpy as b
from mathutils import Matrix, Vector

out = Path(__file__).resolve().parents[2] / 'content/ship/starter_trial'
b.ops.wm.read_factory_settings(use_empty=True)


def finish(name, colour, metal=0.0):
    material = b.data.materials.new(name)
    material.use_nodes = True
    shader = material.node_tree.nodes.get('Principled BSDF')
    shader.inputs['Base Color'].default_value = (*colour, 1)
    shader.inputs['Metallic'].default_value = metal
    return material


ivory = finish('Enamel', (.84, .75, .58))
steel = finish('Steel', (.24, .29, .31), .43)
ink = finish('Rubber', (.022, .033, .045))
gold = finish('Ochre', (.94, .44, .055))
wood = finish('Teak', (.42, .135, .047))
red = finish('Vinyl', (.72, .092, .042))
sea = finish('Seagreen', (.036, .23, .25))
mint = finish('Mint', (.14, .91, .64))


def soften(m, radius):
    obj = b.context.object
    obj.data.materials.append(m)
    bevel = obj.modifiers.new('Edge', 'BEVEL')
    bevel.width = radius
    bevel.segments = 3
    return obj


# Ship coordinates, glTF Y up. Heights start at the lower face.
def box(x, y, z, w, h, d, m, r=.012):
    b.ops.mesh.primitive_cube_add(size=1, location=(x, -z, y+h/2))
    obj = b.context.object
    obj.data.transform(Matrix.Diagonal((w, d, h, 1)))
    return soften(m, r)


def drum(x, y, z, r, h, m):
    b.ops.mesh.primitive_cylinder_add(vertices=24, radius=r, depth=h, location=(x, -z, y+h/2))
    return soften(m, min(.01, h*.25))


def export(name):
    b.ops.object.select_all(action='SELECT')
    b.ops.object.convert(target='MESH')
    b.ops.object.join()
    b.ops.object.transform_apply(location=True, rotation=True, scale=True)
    obj = b.context.object
    obj.name = name
    assert all(math.isfinite(v) for vertex in obj.data.vertices for v in vertex.co)
    print(name, tuple(obj.dimensions), len(obj.data.polygons))
    b.ops.export_scene.gltf(filepath=str(out / (name+'.glb')), export_format='GLB')
    b.ops.object.delete()


for y, r, h, m in [(0,.51,.07,steel),(.07,.4,.09,gold),(.16,.29,.25,ink),
                   (.41,.32,.08,ivory),(.49,.2,.21,steel),(.70,.37,.09,ink)]:
    drum(0,y,0,r,h,m)
for i in range(8):
    a = i*math.pi/4
    drum(.454*math.cos(a),.07,.454*math.sin(a),.023,.019,ink)
box(0,.31,-.45,.72,.064,.41,steel)
for i in range(6):
    box(0,.374,-.61+i*.06,.66,.008,.021,ink)
box(0,.76,0,.79,.13,.77,ivory,.054)
box(0,.89,-.05,.67,.145,.68,red,.066)
box(0,.83,.33,.78,.96,.15,ivory,.06).rotation_euler.x = .1
for i in range(3):
    box(0,1.035+i*.206,.215+i*.023,.65,.2,.148,red,.057)
box(0,1.67,.34,.51,.21,.27,ink,.068)
box(0,1.16,.42,.47,.37,.065,sea)
for i in range(3):
    box(0,1.23+i*.05,.455,.295,.018,.02,ink)
for j in [-1,1]:
    box(.417*j,.84,.08,.091,.32,.46,steel,.034)
    box(.427*j,1.10,-.08,.158,.092,.86,wood,.034)
    box(.438*j,1.14,-.43,.248,.098,.365,ivory,.034)
    box(.438*j,1.238,-.43,.223,.019,.335,ink)
    for i in range(3):
        box(j*(.125+.044*i),1.46,.45,.022,.15,.026,gold)
    # Umbilical from the arm controller to the bearing.
    points = [(.438,1.15,-.38),(.434,.85,-.34),(.365,.61,-.27),(.24,.55,-.10),(.17,.56,0)]
    for p,q in zip(points,points[1:]):
        a,c = [Vector((x*j,-z,y)) for x,y,z in (p,q)]
        b.ops.mesh.primitive_cylinder_add(vertices=12, radius=.024, depth=(c-a).length+.014, location=(c+a)/2)
        soften(ink,.002).rotation_euler = (c-a).to_track_quat('Z','Y').to_euler()
for i,m in enumerate([mint,gold,red,ivory]):
    box(-.49,1.257,-.54+i*.072,.073,.029,.044,m)
    box(-.394,1.257,-.54+i*.072,.047,.036,.023,steel).rotation_euler.x = .34
drum(.435,1.257,-.49,.083,.034,steel)
box(.44,1.291,-.52,.014,.01,.087,gold).rotation_euler.z = .53
box(.44,1.257,-.335,.145,.045,.086,mint)
box(0,0,-1.20,.63,.09,.39,steel)
box(0,.08,-1.245,.32,1.59,.18,sea,.045)
box(0,.89,-1.04,1.41,.13,.31,steel)
for j in [-1,1]:
    box(j*.7,.89,-.92,.106,.49,.18,ivory)
    box(j*.7,.95,-.92,.111,.045,.19,gold)
export('command')

# Pivot at the centre of the panel face. Registration in bridge_furniture.rs.
for name,w,h in [('chart',.88,.55),('wing',.46,.345),('strip',.79,.105)]:
    box(0,-h/2-.023,-.065,w+.046,h+.046,.098,ivory,.022)
    box(0,-h/2-.010,-.012,w+.020,h+.020,.018,ink,.007)
    box(0,-h*.41,-.124,w*.77,h*.82,.042,sea)
    for j in [-1,1]:
        box(j*(w/2+.012),-h*.23,-.062,.024,h*.46,.105,gold)
    export('command_'+name)
