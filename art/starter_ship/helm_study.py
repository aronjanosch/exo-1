"""Run in background on Rustbucket-Devices.blend. All readouts are illustrative."""
from pathlib import Path
from mathutils import Vector, Matrix
import bpy as b

s = b.context.scene
out = Path(b.data.filepath).parents[2] / 'bridge435'
out.mkdir(exist_ok=True)
s.timeline_markers.clear()
s.render.resolution_x, s.render.resolution_y = 1120, 630
s.render.resolution_percentage = 100
s.render.engine = 'CYCLES'
s.cycles.device = 'CPU'
s.cycles.samples = 3
s.cycles.use_denoising = True
s.render.image_settings.file_format = 'PNG'
cam = b.data.cameras.new('Eye')
eye = b.data.objects.new('Eye', cam)
s.collection.objects.link(eye)
s.camera = eye
cam.clip_start = .03

def view(name, pos, target, lens=18):
    eye.location = pos
    eye.rotation_euler = (Vector(target)-Vector(pos)).to_track_quat('-Z','Y').to_euler()
    cam.lens = lens
    s.render.filepath = str(out / (name+'.png'))
    b.ops.render.render(write_still=True)

for o in s.objects:
    if o.name.startswith('screen_helm'):
        print('SOCKET',o.name,o.location,flush=True)
view('centre',(-9.96,0,1.94),(-14,0,1.48))
view('offset',(-9.96,-.78,1.94),(-14,0,1.48))

# Hide just the mock pilot's head and headset for seated views.
for o in s.objects:
    x,y,z = o.location
    if o.type == 'MESH' and -11.82<x<-11.62 and abs(y)<.22 and 1.3<z<1.4:
        o.hide_render = True

def phosphor(name, rgb):
    m = b.data.materials.new(name)
    m.use_nodes = True
    nodes = m.node_tree.nodes
    light = nodes.new('ShaderNodeEmission')
    light.inputs[0].default_value = (*rgb,1)
    m.node_tree.links.new(light.outputs[0],nodes.get('Material Output').inputs[0])
    return m

white = phosphor('Paper',(.85,1,.94))
mint = phosphor('Ready',(.06,1,.55))
sky = phosphor('Reference',(.15,.58,1))
black = phosphor('Tube',(.005,.014,.021))
steel = b.data.materials['Steel']

def mark(frame, x, z, text, size, mat=white):
    font = b.data.curves.new(text,'FONT')
    font.body, font.size, font.align_y = text, size, 'CENTER'
    obj = b.data.objects.new(text,font)
    s.collection.objects.link(obj)
    font.materials.append(mat)
    obj.matrix_world = frame @ Matrix.Translation((x,-.004,z)) @ Matrix.Rotation(1.5707963,4,'X')

def block(frame,x,y,z,w,d,h,mat):
    b.ops.mesh.primitive_cube_add(size=1)
    obj=b.context.object
    obj.matrix_world=frame @ Matrix.Translation((x,y,z))
    obj.dimensions=(w,d,h)
    b.ops.object.transform_apply(location=False,rotation=False,scale=True)
    obj.data.materials.append(mat)
    bevel=obj.modifiers.new('Lip','BEVEL')
    bevel.width=min(.009,min(w,d,h)*.24)
    bevel.segments=3

for j in (-1,1):
    pane = s.objects['screen_helm_'+str(j)]
    pane.data.materials[0]=black
    frame=pane.matrix_world.copy()
    if j==1:
        mark(frame,-.25,.127,'01    FLIGHT       SCM',.039,sky)
        mark(frame,-.25,.043,'COUPLED',.073)
        mark(frame,-.25,-.04,'GRAV   ON',.045,mint)
        mark(frame,-.25,-.116,'G-SAFE     ON',.037)
    else:
        mark(frame,-.25,.127,'02   APPROACH',.039,sky)
        mark(frame,-.25,.043,'84 m',.084)
        mark(frame,.045,.034,'AGL',.041,mint)
        mark(frame,-.25,-.04,'DOWN   3.2 m/s',.045)
        mark(frame,-.25,-.116,'GEAR    CMD DN',.037,sky)

pilot=(-11.7,0,1.35)
view('forward',pilot,(-14,0,1.04))
view('starboard',pilot,(-12.695,.99,1.13),34)

# Removable rail across the inner edges of the two desks.
rail = (Matrix.Translation((-12.58,0,1.045)) @ Matrix.Rotation(1.5707963,4,'Z')
        @ Matrix.Rotation(-.32,4,'X'))
block(rail,0,.086,-.038,1.19,.09,.068,steel)
block(rail,0,.059,0,.89,.108,.195,b.data.materials['Petrol'])
block(rail,0,.028,0,.862,.05,.17,b.data.materials['Ink'])
block(rail,0,.004,0,.81,.014,.143,black)
for j in (-1,1):
    block(rail,j*.435,.01,0,.031,.061,.18,b.data.materials['Enamel'])
    for h in [-.063,.063]:
        block(rail,j*.435,-.022,h,.013,.01,.013,steel)
    block(rail,j*.151,0,0,.004,.005,.119,steel)
mark(rail,-.38,.038,'SPEED   m/s',.031,sky)
mark(rail,-.38,-.024,'42',.078)
mark(rail,-.126,.038,'SCM    CPL',.036,mint)
mark(rail,-.126,-.028,'LIM   60',.046)
mark(rail,.173,.038,'AGL    m',.031,sky)
mark(rail,.173,-.024,'84',.078)
mark(rail,.28,-.012,'-3.2',.052)
mark(rail,.28,-.051,'m/s',.022,sky)
view('rail',pilot,(-14,0,1.04))
view('detail',pilot,(-12.58,0,1.045),29)
