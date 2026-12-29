"""Generate original padded leather inserts. Run with Python 3 beside strap.gltf."""
from pathlib import Path
import json
import math
import struct

folder = Path(__file__).parent
raw = bytearray()
views, accessors = [], []

def stream(rows, kind, fmt='f'):
    start = len(raw)
    for row in rows:
        raw.extend(struct.pack('<' + fmt * len(row), *row))
    views.append(dict(buffer=0, byteOffset=start, byteLength=len(raw)-start))
    accessors.append(dict(bufferView=len(views)-1, componentType=5126 if fmt=='f' else 5123,
                          count=len(rows), type=kind))
    while len(raw) % 4:
        raw.append(0)
    return len(accessors)-1

# Single convex insert, shared by both halves. Roll edges into flat leather backing.
p, normals, uv, triangles = [], [], [], []
colors = []
nx, ny = 32, 48
def height(x,y):
    return 0.045 * (1-x**6) * (1-y**16) - 0.006
for j in range(ny+1):
    for i in range(nx+1):
        x,y = i*2/nx-1, j*2/ny-1
        p.append((0.32*x, 0.788*y, height(x,y)))
        dx = 0.27*x**5*(1-y**16)/0.32
        dy = 0.72*y**15*(1-x**6)/0.788
        normals.append(tuple(c/math.sqrt(1+dx*dx+dy*dy) for c in (dx,dy,1)))
        uv.append((0.5+0.203*x, j/ny))
        # Hand-burnished perimeter. glTF colors multiply linear albedo.
        wear = 1 - (1-x*x)**2 * (1-y**8)
        colors.append((round(255-162*wear),round(242-179*wear),round(226-181*wear),255))
        if i and j:
            d=len(p)-1
            a,b,c = d-nx-2,d-nx-1,d-1
            triangles.extend((k,) for k in (a,b,d,a,d,c))
attrs = dict(POSITION=stream(p,'VEC3'), NORMAL=stream(normals,'VEC3'), TEXCOORD_0=stream(uv,'VEC2'))
attrs['COLOR_0'] = stream(colors,'VEC4','B')
accessors[-1].update(componentType=5121, normalized=True)
accessors[0].update(min=list(map(min,zip(*p))), max=list(map(max,zip(*p))))
primitive = dict(attributes=attrs, indices=stream(triangles,'SCALAR','H'), material=0)
# Rolled ridges along both edges of padded leather, tapering into flat ends.
def roll(x,y):
    return .019 * (1-y**8)**2 * (1-x**8)**2 * math.exp(-((abs(x)-.65)/.18)**2)
delta, tilt = [], []
eps = 1e-4
for j in range(ny+1):
    for i in range(nx+1):
        x,y = i*2/nx-1, j*2/ny-1
        delta.append((0,0,roll(x,y)))
        def z(a,b):
            return height(a,b)+roll(a,b)
        dx = (z(x-eps,y)-z(x+eps,y))/(2*eps*.32)
        dy = (z(x,y-eps)-z(x,y+eps))/(2*eps*.788)
        tilt.append(tuple(v/math.sqrt(1+dx*dx+dy*dy)-n for v,n in zip((dx,dy,1),normals[len(tilt)])))
pos = stream(delta,'VEC3')
accessors[pos].update(min=list(map(min,zip(*delta))), max=list(map(max,zip(*delta))))
primitive['targets']=[dict(POSITION=pos, NORMAL=stream(tilt,'VEC3'))]
nodes = []
for side in [-1,1]:
    angle = -side*math.pi/20
    nodes.append(dict(mesh=0, name='lower' if side<0 else 'upper',
                      translation=[0,side*1.823,-0.112], rotation=[math.sin(angle/2),0,0,math.cos(angle/2)]))
pbr = dict(baseColorTexture=dict(index=0),metallicFactor=0,roughnessFactor=0.56)
# Padding springs into shape when fitted. Zero tangents need no buffer entries.
times = stream([(0.,),(.34,),(.56,)],'SCALAR')
accessors[times].update(min=[0.], max=[.56])
def view(data):
    views.append(dict(buffer=0, byteOffset=len(raw), byteLength=len(data)))
    raw.extend(data)
    while len(raw)%4:
        raw.append(0)
    return len(views)-1
keys = {1:(1,1,.15), 2:(0,0,5), 4:(1,1,1.12), 7:(1,1,1)}
sparse = dict(count=len(keys), indices=dict(bufferView=view(bytes(keys)),componentType=5121),
              values=dict(bufferView=view(b''.join(struct.pack('<3f',*row) for row in keys.values()))))
values = len(accessors)
accessors.append(dict(componentType=5126, count=9, type='VEC3', sparse=sparse))
clip = dict(name='Fit', samplers=[dict(input=times,output=values,interpolation='CUBICSPLINE')],
            channels=[dict(sampler=0,target=dict(node=node,path='scale')) for node in range(2)])
# Rounded edge settles as padding expands. Separate flex clip for inspection.
fit_weights = stream([(v,) for v in (0,0,0, 0,1.16,0, 0,1,0)],'SCALAR')
clip['samplers'].append(dict(input=times,output=fit_weights,interpolation='CUBICSPLINE'))
clip['channels'].extend(dict(sampler=1,target=dict(node=i,path='weights')) for i in range(2))
def padding(name, peak, end):
    clock=stream([(0.,),(.42,),(.96,),(1.32,),(1.6,)],'SCALAR')
    accessors[clock].update(min=[0.],max=[1.6])
    vals=stream([(f,) for v in (1.,1.,peak,end+(end-peak)*.08,end) for f in (0.,v,0.)],'SCALAR')
    return dict(name=name,samplers=[dict(input=clock,output=vals,interpolation='CUBICSPLINE')],
                channels=[dict(sampler=0,target=dict(node=i,path='weights')) for i in range(2)])
doc = dict(asset=dict(version='2.0',generator='DrawnUI Atelier'),scene=0,scenes=[dict(nodes=[0,1])],
           nodes=nodes,animations=[clip,padding('Flex',0.,1.),padding('Pressed',0.,0.)],meshes=[dict(primitives=[primitive],weights=[1.0])],materials=[dict(name='leather',pbrMetallicRoughness=pbr)],
           textures=[dict(source=0)],images=[dict(uri='leather.jpg')],accessors=accessors,bufferViews=views,
           buffers=[dict(uri='strap.bin', byteLength=len(raw))])
(folder/'strap.gltf').write_text(json.dumps(doc,indent=2)+'\n',encoding='utf8')
(folder/'strap.bin').write_bytes(raw)
