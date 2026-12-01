"""Write deterministic RGBA/wire-frame hashes for all built-in Face variants.

Run OUTPUT.json against each version, then compare the resulting JSON mappings.
Uses packaged fonts, synthetic sensors and no hardware I/O.
"""
from datetime import datetime
import hashlib,json,sys
from pathlib import Path
from lumi import faces,overlay,font_catalog
from lumi.widgets import DrawContext
from lumi.widgets.fonts import FontResolver
out={};fonts=FontResolver();catalog,_=faces.catalog()
for face_id,doc in catalog.items():
 if not face_id.startswith('builtin:'):continue
 for entry in font_catalog.entries():
  for unit in ('MHz','GHz'):
   for clock in ('24h','12h'):
    layout=faces.compile_layout(doc,{'font_family':'builtin:'+entry['id'],'frequency_unit':unit,'time_format':clock})
    for n in range(10):
     metrics=faces.sample_metrics(n>=4)
     metrics['clock.time'].text=('00:00','11:59','12:00','23:59')[n%4]
     if n==8:metrics.pop('cpu.freq',None);metrics.pop('gpu.temp',None)
     if n==9:metrics={}
     ctx=DrawContext(480,datetime(2026,12,1,12),metrics,fonts)
     layer=layout.render(ctx)
     frame=overlay.encode_frame(layer,480,480)
     key='/'.join((face_id,entry['id'],unit,clock,str(n)))
     out[key]=[hashlib.sha256(layer.tobytes()).hexdigest(),hashlib.sha256(frame.bgra+frame.mask).hexdigest()]
Path(sys.argv[1]).write_text(json.dumps(out,sort_keys=True))
print(len(out),'exact frame/mask cases')
