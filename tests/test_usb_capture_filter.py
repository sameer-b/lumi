import ctypes
import importlib.util
from pathlib import Path

path=Path(__file__).resolve().parents[1]/'tools/capture_usb_acks.py'
spec=importlib.util.spec_from_file_location('usb_capture_filter',path);capture=importlib.util.module_from_spec(spec);spec.loader.exec_module(capture)


def header(bus=5,device=73,event=b'C',endpoint=0x81):
    return capture.Header(bus=bus,device=device,event=event,endpoint=endpoint,transfer=3,data_flag=b'\0',length=1024)


def test_layout_and_other_devices_are_filtered_before_serialization():
    assert ctypes.sizeof(capture.Header)==64
    assert capture.record(header(device=2),b'private unrelated input',5,73) is None
    assert capture.record(header(bus=6),b'private unrelated input',5,73) is None


def test_only_in_prefix_and_recognized_overlay_headers_are_retained():
    row=capture.record(header(),b'seq_png_init_sucess'+b'\0'*100,5,73)
    assert len(bytes.fromhex(row['in_prefix_hex']))==64
    row=capture.record(header(event=b'S',endpoint=1),b'private framebuffer pixels'*4,5,73)
    assert 'in_prefix_hex' not in row and 'overlay_command' not in row
    packet=b'\xca\xef\x69'+(921600).to_bytes(4,'big')+b'\0'*30
    row=capture.record(header(event=b'S',endpoint=1),packet,5,73)
    assert row['overlay_command']==202 and row['argument']==921600
