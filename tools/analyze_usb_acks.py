"""Summarize a filtered capture without treating HCD events as physical-wire proof."""
import argparse
from collections import Counter
import json
from pathlib import Path


def analyze(records):
    frames=[];current=None;counts=Counter();summary=None;header=None
    for row in records:
        if row.get('type')=='header':header=row
        if row.get('type')=='summary':summary=row
        if row.get('type')!='event':continue
        if row['event']=='C':counts[(row['transfer'],row['endpoint'],row['status'])]+=1
        if row.get('overlay_command')==202:
            current={'start_time_s':row['time_s'],'mask_time_s':None,'submitted_bytes':row['length'],
                     'completed_bytes':0,'first_color_data_time_s':None,'last_color_completion_time_s':None,'bulk_out_errors':[],'ack_times_s':[],'other_bulk_in':0}
            frames.append(current);continue
        if current is None:continue
        if row.get('overlay_command')==208:current['mask_time_s']=row['time_s'];continue
        if current['mask_time_s'] is not None:continue
        if row['endpoint']==1:
            if row['event']=='S':
                current['submitted_bytes']+=row['length']
                if current['first_color_data_time_s'] is None:current['first_color_data_time_s']=row['time_s']
            elif row['event']=='C':
                current['completed_bytes']+=row['length'];current['last_color_completion_time_s']=row['time_s']
                if row['status']:current['bulk_out_errors'].append(row['status'])
        if row['event']=='C' and row['endpoint']==129 and row['length']:
            if bytes.fromhex(row.get('in_prefix_hex','')).rstrip(b'\0 \r\n')==b'seq_png_init_sucess':
                current['ack_times_s'].append(row['time_s'])
            else:current['other_bulk_in']+=1
    complete=[row for row in frames if row['mask_time_s'] is not None]
    reliable=bool(summary and summary.get('completed') and not summary.get('dropped_events'))
    return {'header':header,'capture':summary,'trace_complete_without_drops':reliable,'complete_color_cycles':len(complete),
            'cycles_with_ack':sum(bool(row['ack_times_s']) for row in complete),
            'cycles_without_ack':sum(not row['ack_times_s'] for row in complete),
            'partial_color_cycles':len(frames)-len(complete),'cycles':complete,
            'completion_counts':[{'transfer':key[0],'endpoint':key[1],'status':key[2],'count':value} for key,value in sorted(counts.items())],
            'limits':'ACK payload observations are prefixes only. HCD-level evidence, not physical-wire proof. Drop-free capture is required before interpreting absent ACKs; edge cycles are excluded.'}


def main():
    parser=argparse.ArgumentParser(description=__doc__);parser.add_argument('input',type=Path);parser.add_argument('output',type=Path)
    args=parser.parse_args()
    with args.input.open() as stream:result=analyze(json.loads(line) for line in stream)
    args.output.write_text(json.dumps(result,indent=2)+'\n')


if __name__=='__main__':main()
