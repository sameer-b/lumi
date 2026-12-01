"""Generate original colorful, maximalist and minimalist Face art and manifests."""
import hashlib
from io import BytesIO
import json
from pathlib import Path
from PIL import Image, ImageDraw

ROOT = Path(__file__).resolve().parents[1]
ARTWORK = ROOT / 'src/lumi/face_data/artwork'
ASSETS = {}


def card(x, y, width, height, top, bottom, edge, radius=28, motif=False):
    scale = 3
    mask = Image.new('L', (width*scale, height*scale))
    ImageDraw.Draw(mask).rounded_rectangle((0,0,width*scale-1,height*scale-1), radius=radius*scale, fill=255)
    image = Image.new('RGB',(width,height))
    draw = ImageDraw.Draw(image)
    for row in range(height):
        t=row/max(1,height-1)
        draw.line((0,row,width,row), fill=tuple(round(a*(1-t)+b*t) for a,b in zip(top,bottom)))
    if motif:
        # Decorative dots/arcs are baked into one image; never a polling animation.
        for col in range(12,width,28):
            for row in range(12,height,28):
                color=tuple(round(a*.84+b*.16) for a,b in zip(image.getpixel((col,row)),edge))
                draw.ellipse((col,row,col+2,row+2),fill=color)
        for inset in (15,22,29):
            draw.arc((width-100-inset,-80+inset,width+90-inset,110+inset),30,160,fill=edge,width=1)
    draw.rounded_rectangle((1,1,width-2,height-2),radius=radius,outline=edge,width=2)
    image=image.convert('RGBA');image.putalpha(mask.resize((width,height),Image.Resampling.LANCZOS))
    stream=BytesIO();image.save(stream,format='PNG',optimize=True);data=stream.getvalue()
    digest=hashlib.sha256(data).hexdigest();name='collection-'+digest[:12]
    ARTWORK.mkdir(exist_ok=True);(ARTWORK/(digest+'.png')).write_bytes(data)
    ASSETS[name]={'path':'assets/'+name+'.png','kind':'image','sha256':digest,'bytes':len(data),
        'author':'Lumi contributors','license':'GPL-3.0-or-later',
        'notice':'Original procedural collection artwork by Lumi contributors. Generated with tools/build_collection_themes.py. GPL-3.0-or-later; see LICENSE.'}
    return {'type':'image','asset':name,'pos':[x,y],'size':[width,height],'anchor':'nw'}


def text(value,x,y,size,color='#FFFFFF',static=False,fmt=None,plate=None):
    w={'type':'text','text' if static else 'data':value,'pos':[x,y],'size':size,'color':color}
    if fmt:w['format']=fmt
    if plate is not None:w.update(plate=plate,backing_override=True)
    return w


def pill(color, border=None):
    return {'color':color,'alpha':255,'pad':9,'radius':16,'border_width':1 if border else 0,'border_color':border or color}


def bar(role,x,y,width,color,bg='#293C48'):
    return {'type':'bar','data':role,'rect':[x,y,width,6],'radius':3,'fg':color,'bg':bg}


def save(slug,name,description,font,accent,widgets):
    doc={'schema_version':7,'id':slug,'name':name,'description':description,
        'author':'Lumi contributors','license':'GPL-3.0-or-later','version':'1.0',
        'panel':{'width':480,'height':480,'shape':'round'},
        'defaults':{'accent':accent,'frequency_unit':'GHz','font_family':'builtin:'+font,'font_style':'Regular'},
        'assets':{w['asset']:ASSETS[w['asset']] for w in widgets if w['type']=='image'},
        'layout':{'interval':2,'widgets':widgets}}
    (ROOT/'src/lumi/face_data'/(slug+'.json')).write_text(json.dumps(doc,indent=2)+'\n')


def main():
    save('color-sunrise','Color · Sunrise','Warm peach and coral clock cards, with violet fastest-core telemetry. Colorful type and rounded shapes leave your media visible.','inter','#5B348C',[
        text('clock.date',240,108,19,'#FFE5CD',plate=pill('#643D46')),
        card(76,148,328,126,(255,208,157),(250,147,146),(255,229,181)),
        text('clock.time',240,210,72,'#503348'),
        text('cpu.freq',240,325,32,'$accent',fmt='{frequency}',plate=pill('#E3D4FA','#F5EBFF')),
        text('cpu.temp',240,385,18,'#FFE2C3',fmt='CPU {value:.0f}{unit}',plate=pill('#643D46'))])
    save('color-lagoon','Color · Lagoon','Seafoam, blue and lemon accents in a compact aquatic dashboard. Clock, fastest core and temperatures are readable over video.','inter','#E6FF8D',[
        text('clock.date',240,102,18,'#BDFFF2',plate=pill('#143F48')),
        card(88,145,304,120,(32,125,144),(18,67,104),(120,238,213)),
        text('clock.time',240,205,68,'#F1FFF1'),
        card(108,294,264,92,(20,74,76),(17,43,62),(112,219,201),radius=22),
        text('cpu.freq',240,322,30,'$accent',fmt='{frequency}'),
        text('cpu.temp',176,357,17,'#B4F3E6',fmt='CPU {value:.0f}{unit}'),
        text('gpu.temp',303,357,17,'#91D3FF',fmt='GPU {value:.0f}{unit}')])
    save('color-confetti','Color · Confetti','A playful hot-pink clock with mango and sky-blue activity strips. Static decorative confetti adds color without animation overhead.','spacegrotesk','#FFF3A1',[
        text('clock.date',240,99,18,'#FFD9F3',plate=pill('#502B57')),
        card(82,140,316,116,(150,50,142),(83,41,112),(255,146,218),motif=True),
        text('clock.time',240,198,68,'#FFF5CD'),
        card(105,286,270,46,(255,207,119),(255,177,123),(255,234,178),radius=18),
        text('cpu.load',180,309,17,'#5D325A',fmt='CPU {value:.0f}{unit}'),
        bar('cpu.load',258,306,89,'#894276','#E9A676'),
        card(105,347,270,46,(139,217,247),(128,179,242),(194,247,255),radius=18),
        text('mem.load',180,370,17,'#273E75',fmt='RAM {value:.0f}{unit}'),
        bar('mem.load',258,367,89,'#46589F','#8BB3DE')])
    save('maximal-command','Maximal · Command','A dense precision console: time, fastest-core frequency, CPU/GPU temperatures, utilization and memory. Cyan, amber and green on a gridded navy card.','jetbrainsmono','#8DFFBA',[
        text('clock.time',240,92,27,'#E1F5FF',plate=pill('#12283B','#548195')),
        card(63,133,354,248,(18,42,62),(10,22,39),(85,161,178),radius=24,motif=True),
        text('SYSTEM / LIVE',240,155,12,'#91B8CB',static=True),
        text('cpu.freq',240,195,43,'$accent',fmt='{frequency}'),
        text('cpu.temp',165,242,20,'#FFCF83',fmt='CPU {value:.0f}{unit}'),
        text('gpu.temp',314,242,20,'#91DFFF',fmt='GPU {value:.0f}{unit}'),
        text('cpu.load',151,282,16,'#FFCF83',fmt='CPU {value:.0f}{unit}'),
        bar('cpu.load',233,279,151,'#FFCF83'),
        text('mem.load',151,319,16,'#91DFFF',fmt='RAM {value:.0f}{unit}'),
        bar('mem.load',233,316,151,'#91DFFF'),
        text('mem.used',240,355,17,'#A8C7DC',fmt='MEMORY {value:.1f} {unit}'),
        text('clock.date',240,414,17,'#BCD5E5',plate=pill('#12283B'))])
    save('maximal-festival','Maximal · Festival','A vibrant maximalist instrument panel: violet, fuchsia, citrus and turquoise with a bold clock and complete performance readouts.','spacegrotesk','#FFF38E',[
        text('clock.date',240,93,18,'#FFDAEF',plate=pill('#4A2455')),
        card(64,135,352,250,(80,36,113),(35,26,76),(242,128,214),radius=30,motif=True),
        text('clock.time',240,178,48,'#FFF4F5'),
        text('cpu.freq',240,232,35,'$accent',fmt='{frequency}'),
        text('cpu.temp',165,274,19,'#FFA8CE',fmt='CPU {value:.0f}{unit}'),
        text('gpu.temp',313,274,19,'#8BFFDB',fmt='GPU {value:.0f}{unit}'),
        text('cpu.load',154,317,16,'#FFA8CE',fmt='CPU {value:.0f}{unit}'),
        bar('cpu.load',235,314,145,'#FF83C2','#653465'),
        text('mem.load',154,353,16,'#8BFFDB',fmt='RAM {value:.0f}{unit}'),
        bar('mem.load',235,350,145,'#65F4D6','#384C69'),
        text('F E S T I V A L',240,417,11,'#FFE3F5',static=True,plate=pill('#4A2455'))])
    save('minimal-paper','Minimal · Paper','Quiet ivory typography on a warm paper card. Just the clock and date; no native sensor polling.','inter','#37332F',[
        card(97,164,286,148,(251,247,235),(235,228,211),(255,253,245),radius=18),
        text('clock.time',240,222,65,'$accent'),
        text('clock.date',240,278,18,'#776B5F')])
    save('minimal-focus','Minimal · Focus','A clear monochrome clock and a small date with individual dark backings. Generous space, no artwork and no native sensor polling.','inter','#FFFFFF',[
        text('clock.time',240,218,70,'$accent',plate={'color':'#11131A','alpha':255,'pad':17,'radius':24,'border_width':1,'border_color':'#48505D'}),
        text('clock.date',240,302,18,'#C7CDD7',plate=pill('#11131A'))])


if __name__=='__main__':main()
