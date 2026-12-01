"""Read-only finite-soak analysis; never compares counters across owner lifetimes."""
import argparse
from datetime import datetime, timezone
import json
from pathlib import Path


def summarize(records, partial=False):
    samples=[row['report'] for row in records if row.get('type')=='sample']
    errors=[row for row in records if row.get('type')=='error']
    endings=[row for row in records if row.get('type')=='summary']
    result={'checked_utc':datetime.now(timezone.utc).isoformat(),'samples':len(samples),'read_errors':len(errors),
            'partial_last_record':partial,'capture_summary':endings[-1] if endings else None,
            'owner_pids':sorted({s['process']['pid'] for s in samples}),
            'states':sorted({s.get('owner',{}).get('state','unknown') for s in samples}),
            'all_media_playing':bool(samples) and all(s.get('owner',{}).get('media_playing') is True for s in samples),
            'physical_visual_validation':False}
    reset=any(b['process']['pid']!=a['process']['pid'] or b['elapsed_s']<a['elapsed_s'] or b['process']['cpu_s']<a['process']['cpu_s'] for a,b in zip(samples,samples[1:]))
    result['owner_lifetime_changed']=reset
    rss=[s['process']['rss_bytes'] for s in samples if s['process'].get('rss_bytes') is not None]
    if rss:result['rss_bytes']={'first':rss[0],'last':rss[-1],'min':min(rss),'max':max(rss)}
    result['failure_deltas']={};result['counter_deltas']={}
    if len(samples)>1 and not reset:
        a,b=samples[0],samples[-1];elapsed=b['elapsed_s']-a['elapsed_s'];result['observed_s']=elapsed
        result['cpu_percent_one_core']=100*(b['process']['cpu_s']-a['process']['cpu_s'])/elapsed if elapsed>0 else None
        result['failure_deltas']={key:b['stages'].get(key,{}).get('failures',0)-a['stages'].get(key,{}).get('failures',0) for key in set(a['stages'])|set(b['stages'])}
        result['counter_deltas']={key:b['counters'].get(key,0)-a['counters'].get(key,0) for key in set(a['counters'])|set(b['counters'])}
    failures={key:value for key,value in result['failure_deltas'].items() if value>0}
    result['recorded_stage_failures']=failures
    result['reliability_events']={key:value for key,value in result['counter_deltas'].items() if value>0 and key in {'overlay.render_failures','overlay.send_failures','overlay.budget_skips'}}
    headers=[row for row in records if row.get('type')=='header']
    required=headers[0].get('duration_s',0) if headers else 0
    completed=bool(headers and type(required) in (int,float) and 1<=required<=86400
                   and endings and endings[-1].get('completed') and not partial
                   and endings[-1].get('elapsed_s',0)>=required and len(samples)>1)
    review=bool(errors or failures or result['reliability_events'] or reset or result['states']!=['ready'] or not result['all_media_playing'])
    result['verdict']='in_progress_or_incomplete' if not completed else ('needs_review' if review else 'completed_without_recorded_application_failures')
    result['limits']='Sampled application telemetry only; no bus, physical visual/lifecycle, kernel-wakeup or wall-power qualification.'
    return result


def read_report(path):
    path=Path(path)
    if path.stat().st_size>64*1024*1024:raise ValueError('Soak file exceeds 64 MiB.')
    records=[];partial=False
    with path.open() as stream:
        for index,line in enumerate(stream):
            if index>=10000:raise ValueError('Soak file exceeds the bounded record count.')
            try:records.append(json.loads(line))
            except json.JSONDecodeError:
                if not line.endswith('\n'):partial=True
                else:raise
    return summarize(records,partial)


def main():
    parser=argparse.ArgumentParser(description=__doc__);parser.add_argument('input',type=Path);parser.add_argument('output',type=Path)
    args=parser.parse_args();args.output.write_text(json.dumps(read_report(args.input),indent=2)+'\n')


if __name__=='__main__':main()
