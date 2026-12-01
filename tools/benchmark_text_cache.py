"""Synthetic production-renderer benchmark; no panel or native sensors used.

Run CASE OUTPUT.json; cases use 240 ticks and changing readings never sleep.
"""
import argparse
from datetime import datetime
import hashlib
import json
from pathlib import Path

from lumi import faces,overlay
from lumi.performance import Recorder,recording,count

parser=argparse.ArgumentParser();parser.add_argument('case',choices=('pulse-static','pulse-changing','telemetry-changing'));parser.add_argument('output');args=parser.parse_args()
slug='builtin:telemetry' if args.case=='telemetry-changing' else 'builtin:rgb-pulse'
doc=faces.get(slug)
options={} if args.case=='telemetry-changing' else {'time_format':'12h'}
class Samples:
    iteration=0
    def poll(self):
        i=self.iteration;self.iteration+=1
        self.values=faces.sample_metrics()
        if args.case!='pulse-static':
            for key,value in {'cpu.freq':4200+(i*17)%1800,'cpu.temp':35+i%50,'gpu.temp':40+(i*3)%45,'cpu.load':(i*7)%101,'mem.load':(i*3)%101}.items():
                self.values[key].value=value
                self.values[key].rate=min(1,value/100) if key!='cpu.freq' else 0
            self.values['clock.time'].text=f'14:{35+(i//30)%20:02d}'
    def get(self,key):return self.values.get(key)
class Sink:
    def __init__(self):self.digest=hashlib.sha256();self.frames=0
    def push_overlay_frame(self,frame):
        self.frames+=1;self.digest.update(frame.bgra);self.digest.update(frame.mask)
        count('overlay.color_bytes',len(frame.bgra));count('overlay.mask_bytes',len(frame.mask))
recorder=Recorder();sink=Sink()
with recording(recorder):
    renderer=overlay.OverlayRenderer({'layout':'face','face':{'definition':doc,'options':options}},metrics=Samples(),log_frames=False)
    for _ in range(240):renderer.tick(sink)
result=recorder.snapshot();result['case']=args.case;result['frames']=sink.frames;result['output_sha256']=sink.digest.hexdigest();result['cache']=renderer.layout._static.info()
Path(args.output).write_text(json.dumps(result,indent=2))
print(args.case,result['process']['cpu_s'],result['stages']['overlay.render']['mean_ms'],sink.frames)
