from copy import deepcopy
import importlib.util
from pathlib import Path


def load(name):
    path=Path(__file__).resolve().parents[1]/('tools/'+name+'.py')
    spec=importlib.util.spec_from_file_location(name,path);module=importlib.util.module_from_spec(spec);spec.loader.exec_module(module)
    return module


def samples():
    a={'process':{'pid':1,'cpu_s':1.,'rss_bytes':100},'elapsed_s':100.,'owner':{'state':'ready','media_playing':True},
       'stages':{'usb':{'failures':0}},'counters':{'overlay.frames_sent':2}}
    b=deepcopy(a);b['elapsed_s']=110;b['process']['cpu_s']=1.1;b['counters']['overlay.frames_sent']=4
    return [{'type':'header','duration_s':10},{'type':'sample','report':a},{'type':'sample','report':b},
            {'type':'summary','completed':True,'elapsed_s':10}]


def test_soak_report_requires_complete_duration_and_no_failures():
    tool=load('summarize_soak');rows=samples();report=tool.summarize(rows)
    assert report['verdict']=='completed_without_recorded_application_failures'
    assert abs(report['cpu_percent_one_core']-1)<.0001
    assert report['counter_deltas']['overlay.frames_sent']==2
    assert tool.summarize(rows[1:])['verdict']=='in_progress_or_incomplete'
    rows[-1]['elapsed_s']=9
    assert tool.summarize(rows)['verdict']=='in_progress_or_incomplete'


def test_owner_changes_and_partial_files_never_produce_comparable_success():
    tool=load('summarize_soak');rows=samples();rows[2]['report']['process']['pid']=2
    result=tool.summarize(rows)
    assert result['verdict']=='needs_review' and 'cpu_percent_one_core' not in result
    assert tool.summarize(samples(),partial=True)['verdict']=='in_progress_or_incomplete'
    rows=samples();rows[2]['report']['stages']['usb']['failures']=1
    assert tool.summarize(rows)['recorded_stage_failures']=={'usb':1}


def test_usb_analysis_excludes_partial_cycles_and_does_not_hide_capture_loss():
    tool=load('analyze_usb_acks')
    rows=[{'type':'event','event':'S','endpoint':1,'transfer':3,'status':-115,'length':250,'time_s':1,'overlay_command':202},
          {'type':'event','event':'C','endpoint':1,'transfer':3,'status':0,'length':250,'time_s':2},
          {'type':'event','event':'S','endpoint':1,'transfer':3,'status':-115,'length':250,'time_s':4,'overlay_command':208},
          {'type':'event','event':'S','endpoint':1,'transfer':3,'status':-115,'length':250,'time_s':6,'overlay_command':202},
          {'type':'summary','completed':True,'dropped_events':1}]
    result=tool.analyze(rows)
    assert result['complete_color_cycles']==1 and result['partial_color_cycles']==1
    assert result['cycles_without_ack']==1 and not result['trace_complete_without_drops']
