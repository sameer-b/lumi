"""Regenerate original glass Face artwork and manifests; requires Pillow only."""
import hashlib
import json
import math
from io import BytesIO
from pathlib import Path
from PIL import Image, ImageDraw, ImageColor

root=Path(__file__).resolve().parents[1]
art=root/'src/lumi/face_data/artwork'
art.mkdir(exist_ok=True)
assets={}

def plate(rect,color,radius=28):
    return {'type':'plate','rect':rect,'radius':radius,'color':color,'alpha':255}
def glass(x,y,w,h,edge,fill,inner,glint):
    # Pre-baked shading: the panel cannot sample/blur its playing video.
    # Opaque card interiors keep preview and physical rendering consistent.
    mask=Image.new('L',(w*3,h*3),0)
    ImageDraw.Draw(mask).rounded_rectangle((0,0,w*3-1,h*3-1),radius=28*3,fill=255)
    mask=mask.resize((w,h),Image.Resampling.LANCZOS)
    tile=Image.new('RGBA',(w,h));pixels=tile.load()
    top,bottom=ImageColor.getrgb(inner),ImageColor.getrgb(fill)
    for py in range(h):
        t=py/max(1,h-1)
        for px in range(w):
            # A broad diagonal glint, with a soft vertical lighting falloff.
            shine=0.12*math.exp(-((px/w+t*0.65-0.36)/0.40)**2)*(1-t)**2
            rgb=[round((a*(1-t)+b*t)*(1-shine)+255*shine) for a,b in zip(top,bottom)]
            pixels[px,py]=(*rgb,255)
    tile.putalpha(mask)
    rim=Image.new('RGBA',(w*3,h*3))
    draw=ImageDraw.Draw(rim)
    draw.rounded_rectangle((1,1,w*3-2,h*3-2),radius=28*3,outline=edge,width=3)
    draw.line((27*3,2,w*3-28*3,2),fill=glint,width=3)
    draw.arc((1,1,56*3,56*3),180,265,fill=glint,width=3)
    tile=Image.alpha_composite(tile,rim.resize((w,h),Image.Resampling.LANCZOS))
    out=BytesIO();tile.save(out,format='PNG',optimize=True);data=out.getvalue()
    digest=hashlib.sha256(data).hexdigest()
    name='glass-'+digest[:12]
    (art/(digest+'.png')).write_bytes(data)
    assets[name]={'path':'assets/'+name+'.png','kind':'image','sha256':digest,'bytes':len(data),
                  'author':'Lumi contributors','license':'GPL-3.0-or-later',
                  'notice':'Original procedural glass card artwork by Lumi contributors. Generated with tools/build_glass_themes.py. Licensed under GPL-3.0-or-later; see LICENSE.'}
    return [{'type':'image','asset':name,'pos':[x,y],'size':[w,h],'anchor':'nw'}]
def text(value,x,y,size,color,static=False,fmt=None):
    d={'type':'text','text' if static else 'data':value,'pos':[x,y],'size':size,'color':color}
    if value=='clock.date':d['plate']={'color':'#283345','alpha':255,'pad':8,'radius':15}
    if fmt:d['format']=fmt
    return d

def save(slug,name,desc,accent,widgets):
    doc={'schema_version':5,'id':slug,'name':name,'description':desc,
         'author':'Lumi contributors','license':'GPL-3.0-or-later','version':'1.0',
         'panel':{'width':480,'height':480,'shape':'round'},
         'defaults':{'accent':accent,'frequency_unit':'GHz','font_family':'builtin:inter','font_style':'Regular'},
         'assets':{w['asset']:assets[w['asset']] for w in widgets if w['type']=='image'},
         'layout':{'interval':2,'widgets':widgets}}
    (root/'src/lumi/face_data'/f'{slug}.json').write_text(json.dumps(doc,indent=2)+'\n')

w=[text('clock.date',240,103,22,'#CFDCEA')]
w+=glass(88,143,304,118,'#FFFFFF','#C4D6E8','#DFEAF4','#FFFFFF')
w+=[text('clock.time',240,202,76,'#14263D')]
w+=glass(111,288,258,94,'#E9F6FF','#9EBAD5','#BFD5E9','#FFFFFF')
w+=[text('PERFORMANCE',240,309,12,'#3B5670',True),text('cpu.freq',240,337,30,'#153D64',fmt='{frequency}'),
    text('cpu.temp',180,364,16,'#263F56',fmt='CPU {value:.0f}{unit}'),text('gpu.temp',300,364,16,'#263F56',fmt='GPU {value:.0f}{unit}'),
    plate([211,401,58,5],'$accent',2)]
save('glass-glacier','Glass · Glacier','An iOS-inspired clock in icy blue and pearl, with luminous rounded glass-like cards and clear Inter typography. Includes fastest-core frequency and CPU/GPU temperatures. Decorative glass is simulated; your video remains visible around the cards.','#77BFFF',w)

w=[text('clock.date',240,108,20,'#BBCBDD')]
w+=glass(105,157,270,104,'#6D8DA8','#253E58','#192C42','#B8DBF6')
w+=[text('FASTEST CORE',240,180,12,'#A9C1DB',True),text('cpu.freq',240,219,48,'$accent',fmt='{frequency}')]
for x,role,label in [(108,'cpu.temp','CPU'),(250,'gpu.temp','GPU')]:
    w+=glass(x,289,122,88,'#52657C','#29364C','#1D293D','#90A8C7')
    w+=[text(label,x+61,309,12,'#A7B7CE',True),text(role,x+61,345,30,'#F3F6FF',fmt='{value:.0f}{unit}')]
w+=[plate([211,402,58,5],'$accent',2)]
save('glass-midnight','Glass · Midnight','A macOS-inspired midnight instrument cluster: deep navy, cool blue highlights, softly rounded cards and Inter. Fastest-core frequency takes center stage above CPU/GPU temperatures. Glass-like highlights are rendered locally without video blur.','#64D5FF',w)

w=[text('clock.date',240,104,22,'#E2D3EF')]
w+=glass(98,146,284,115,'#FFF1FF','#CFB9DF','#E8D9EF','#FFFFFF')
w+=[text('clock.time',240,204,70,'#382744')]
for x,role,label in [(106,'cpu.load','CPU'),(246,'mem.load','MEMORY')]:
    w+=glass(x,291,128,88,'#F7E6FF','#B59CCB','#D4BEDF','#FFF9FF')
    w+=[text(label,x+64,311,12,'#5C426F',True),text(role,x+64,344,31,'#372443',fmt='{value:.0f}{unit}'),
        {'type':'bar','data':role,'rect':[x+30,365,68,3],'radius':1,'fg':'$accent','bg':'#AF97C1'}]
w+=[plate([211,402,58,5],'$accent',2)]
save('glass-orchid','Glass · Orchid','An iOS-inspired lavender clock with pearl highlights, pill details and paired CPU/memory tiles. Airy Inter typography and soft lilac surfaces create a gentle desktop-widget aesthetic. Glass is simulated and keeps the surrounding media visible.','#9863C7',w)
