from concurrent.futures import Future
from unittest.mock import Mock,patch

import pytest

from lumi import sensors
from lumi.sensor_hub import SensorHub,decode_samples,wire_snapshot


def test_sample_age_marks_late_values_and_expires_them_without_extending_lifetime():
    now=[0.];source=sensors.Source();source.poll=lambda:{'cpu.test':(42.,'MHz',0.)}
    hub=SensorHub([source],clock=lambda:now[0],autostart=False)
    hub.activate(['cpu.test']);hub.poll_due()
    assert hub.snapshot(['cpu.test'])['cpu.test'].age_s==0
    now[0]=11
    sample=hub.snapshot(['cpu.test'])['cpu.test']
    assert sample.age_s==11 and sample.stale
    now[0]=21
    assert not hub.snapshot(['cpu.test'])
    hub.close()


def test_deliberately_slow_active_provider_is_not_prematurely_marked_delayed():
    now=[0.];source=sensors.Source();source.poll=lambda:{'cpu.test':(42.,'MHz',0.)}
    hub=SensorHub([source],clock=lambda:now[0],autostart=False)
    hub.activate(['cpu.test'],interval=60);hub.poll_due();now[0]=40
    sample=hub.snapshot(['cpu.test'])['cpu.test']
    assert sample.age_s==40 and not sample.stale
    hub.close()


def test_wire_age_is_additive_and_legacy_sample_decoding_still_works():
    source=sensors.Source();source.poll=lambda:{'cpu.test':(42.,'MHz',0.)}
    hub=SensorHub([source],autostart=False);hub.activate(['cpu.test']);hub.poll_due()
    reply=wire_snapshot(hub,{'keys':['cpu.test']});sample=decode_samples(reply['samples'])['cpu.test']
    assert sample.age_s>=0 and not sample.stale
    old={'cpu.old':{'value':1,'unit':'%','rate':.01,'history':[]}}
    assert decode_samples(old)['cpu.old'].age_s is None
    hub.close()


@pytest.mark.parametrize('age',[-1,True,float('inf'),'bad'])
def test_malformed_age_never_discards_an_otherwise_valid_reading(age):
    result=decode_samples({'cpu.test':{'value':42,'unit':'MHz','rate':0,'age_s':age}})
    assert result['cpu.test'].value==42 and result['cpu.test'].age_s is None


def test_status_rows_distinguish_missing_delayed_and_legacy_samples(qt_app):
    from lumi.sensor_status_ui import reading_rows
    rows=reading_rows(['cpu.live','cpu.late','cpu.legacy','cpu.missing'],{'available':True,'samples':{
        'cpu.live':{'value':42,'unit':'MHz','rate':0,'age_s':1,'stale':False},
        'cpu.late':{'value':12,'unit':'%','rate':.12,'age_s':15,'stale':True},
        'cpu.legacy':{'value':8,'unit':'GB','rate':.08}}})
    assert [row[3] for row in rows]==['current','stale','current','missing']
    assert rows[1][2]=='Delayed · 15.0s ago'
    assert rows[2][2]=='Freshness unavailable'
    assert rows[3][1]=='—'


def test_dialog_uses_one_bounded_read_and_stops_while_hidden_or_closed(qt_app):
    from lumi.sensor_status_ui import SensorStatusDialog
    first=Future();second=Future()
    with patch('lumi.sensor_status_ui.ThreadPoolExecutor') as pool:
        executor=pool.return_value;executor.submit.side_effect=[first,second]
        dialog=SensorStatusDialog(['cpu.test'])
        dialog.show();qt_app.processEvents()
        assert executor.submit.call_count==1 and dialog._timer.isActive()
        for _ in range(5):dialog._tick()
        assert executor.submit.call_count==1
        dialog.hide();qt_app.processEvents();assert not dialog._timer.isActive()
        first.set_result({'available':True,'samples':{'cpu.test':{'value':99,'unit':'%','rate':.99,'age_s':0}}})
        dialog.show();qt_app.processEvents()
        assert executor.submit.call_count==2
        assert dialog.table.topLevelItem(0).text(1)=='—'  # Hidden reply was discarded.
        second.set_result({'available':True,'samples':{'cpu.test':{'value':42,'unit':'%','rate':.42,'age_s':1}}})
        dialog._tick();assert dialog.table.topLevelItem(0).text(1)=='42.0 %'
        dialog.reject();qt_app.processEvents()
        assert not dialog._timer.isActive() and dialog._closed
        executor.shutdown.assert_called_once_with(wait=False,cancel_futures=True)
        dialog.deleteLater();qt_app.processEvents()


def test_sensor_status_never_starts_service_or_sends_serial_operations(qt_app):
    from lumi.sensor_status_ui import SensorStatusDialog
    with patch('lumi.sensor_status_ui.ServiceClient') as client,patch('lumi.service.ensure_service') as start:
        client.return_value.request.return_value={'available':False,'samples':{}}
        dialog=SensorStatusDialog(['cpu.freq'])
        assert dialog._read()=={'available':False,'samples':{}}
        client.return_value.request.assert_called_once_with('metrics',keys=['cpu.freq'])
        start.assert_not_called();dialog._dispose();dialog.deleteLater();qt_app.processEvents()


def test_minimized_status_window_pauses_polling(qt_app):
    from lumi.sensor_status_ui import SensorStatusDialog
    with patch('lumi.sensor_status_ui.ThreadPoolExecutor') as pool:
        pending=Future();pool.return_value.submit.return_value=pending
        dialog=SensorStatusDialog(['cpu.freq']);dialog.show();qt_app.processEvents()
        assert dialog._timer.isActive()
        dialog.showMinimized();qt_app.processEvents()
        assert not dialog._timer.isActive()
        dialog._tick();assert pool.return_value.submit.call_count==1
        dialog.showNormal();qt_app.processEvents();assert dialog._timer.isActive()
        dialog.reject();dialog.deleteLater();qt_app.processEvents()


def test_age_uses_the_same_winning_provider_as_the_reading():
    now=[0.]
    first,second=sensors.Source(),sensors.Source()
    first.poll=lambda:{'cpu.test':(1,'MHz',0)}
    second.poll=lambda:{'cpu.test':(2,'MHz',0)}
    hub=SensorHub([first,second],clock=lambda:now[0],autostart=False)
    hub.activate(['cpu.test']);hub.poll_due()
    now[0]=11;hub._sampled[id(first)]=5
    sample=hub.snapshot(['cpu.test'])['cpu.test']
    assert sample.value==2 and sample.age_s==11 and sample.stale
    hub.close()
