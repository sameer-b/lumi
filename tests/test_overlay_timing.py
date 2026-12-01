from types import SimpleNamespace
from unittest.mock import Mock, patch
import errno

import pytest
from PIL import Image

from lumi import media, overlay
from lumi.device import Device


class Clock:
    now=0.
    def monotonic(self):return self.now
    def sleep(self,seconds):self.now+=seconds


def read(parts):
    clock=Clock();incoming=iter(parts)
    lcd=SimpleNamespace(serial_readall=lambda: next(incoming,b''))
    with patch.object(media.time,'monotonic',clock.monotonic),patch.object(media.time,'sleep',clock.sleep):
        value=media.read_overlay_ack(lcd)
    return value,clock.now


def test_ack_waits_for_complete_token_and_quiet_settle():
    (reply,known),elapsed=read([b'seq_png_',b'init_sucess'+b'\0'*30])
    assert reply=='seq_png_init_sucess' and known
    assert .5<=elapsed<.7


@pytest.mark.parametrize('parts',[[],[b'unknown'],[b'seq_png_init_sucess_extra']])
def test_absent_or_unknown_ack_keeps_full_deadline(parts):
    (_,known),elapsed=read(parts)
    assert not known and 2<=elapsed<2.1


def test_delayed_error_and_noisy_replies_require_reconnect():
    with pytest.raises(OSError) as exc:read([b'seq_png_init_sucess',b'error'])
    assert exc.value.errno==errno.EPROTO
    with pytest.raises(OSError):read([b'x'*65537])


def device(rom=89,mode='auto'):
    dev=Device.__new__(Device);dev.width=dev.height=480;dev.size='2.1"';dev.overlay_timing=mode
    dev.lcd=SimpleNamespace(rom_version=rom,WriteData=Mock(),serial_flush_input=Mock(),serial_flush_output=Mock())
    return dev


def test_responsive_timing_retains_commands_and_pre_data_settle():
    dev=device()
    with patch.object(media,'read_text',return_value='') as drain,patch.object(media,'read_overlay_ack',return_value=('seq_png_init_sucess',True)) as ack:
        dev.push_overlay_frame(Image.new('RGBA',(480,480),'white'))
    assert [c.args[1] for c in drain.call_args_list]==[2.,.3,1.]
    ack.assert_called_once()
    assert dev.lcd.WriteData.call_args_list[0].args[0][0]==0xCA
    assert any(c.args[0][0]==0xD0 for c in dev.lcd.WriteData.call_args_list if len(c.args[0])==250)


@pytest.mark.parametrize('rom,mode',[(90,'auto'),(89,'conservative'),(None,'auto')])
def test_unsupported_or_conservative_profiles_keep_original_windows(rom,mode):
    dev=device(rom,mode)
    with patch.object(media,'read_text',return_value='') as drain,patch.object(media,'read_overlay_ack') as ack:
        dev.push_overlay_frame(Image.new('RGBA',(480,480),'white'))
    assert [c.args[1] for c in drain.call_args_list]==[2.,2.,.3,3.]
    ack.assert_not_called()


def test_unrecognized_reply_disables_acceleration_for_connection():
    dev=device()
    with patch.object(media,'read_text',return_value='') as drain,patch.object(media,'read_overlay_ack',return_value=('unknown',False)) as ack:
        dev.push_overlay_frame(Image.new('RGBA',(480,480),'white'))
        dev.push_overlay_frame(Image.new('RGBA',(480,480),'white'))
    ack.assert_called_once()
    assert [c.args[1] for c in drain.call_args_list]==[2.,.3,3.,2.,2.,.3,3.]


def test_full_conservative_success_rearms_faster_profile_for_next_frame():
    dev=device()
    with patch.object(media,'read_text',return_value='seq_png_init_sucess'),patch.object(media,'read_overlay_ack',side_effect=[('unknown',False),('seq_png_init_sucess',True)]) as ack:
        dev.push_overlay_frame(Image.new('RGBA',(480,480),'white'))
        assert dev._overlay_fast_disabled
        dev.push_overlay_frame(Image.new('RGBA',(480,480),'white'))
        assert not dev._overlay_fast_disabled
        dev.push_overlay_frame(Image.new('RGBA',(480,480),'white'))
    assert ack.call_count==2
