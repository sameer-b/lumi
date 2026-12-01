"""Bounded usbmon capture: persist one verified LCD only, never other USB payloads.

Requires an already available /dev/usbmonBUS and permission to read it. Does not
load modules, alter permissions, open serial, or issue device commands. Linux
usbmon records HCD events, not an independent physical-wire observation.
"""
import argparse
import ctypes
import errno
import fcntl
import json
import os
from pathlib import Path
import resource
import select
import struct
import time


class Header(ctypes.Structure):
    _fields_ = [('id', ctypes.c_uint64), ('event', ctypes.c_char), ('transfer', ctypes.c_uint8),
        ('endpoint', ctypes.c_uint8), ('device', ctypes.c_uint8), ('bus', ctypes.c_uint16),
        ('setup_flag', ctypes.c_char), ('data_flag', ctypes.c_char), ('seconds', ctypes.c_int64),
        ('microseconds', ctypes.c_int32), ('status', ctypes.c_int32), ('length', ctypes.c_uint32),
        ('captured', ctypes.c_uint32), ('setup', ctypes.c_ubyte*8), ('interval', ctypes.c_int32),
        ('start_frame', ctypes.c_int32), ('flags', ctypes.c_uint32), ('descriptors', ctypes.c_uint32)]


class GetArg(ctypes.Structure):
    _fields_ = [('header', ctypes.c_void_p), ('data', ctypes.c_void_p), ('size', ctypes.c_size_t)]


def record(header, payload, bus, device):
    """Filter before creating any persistent event; omit outgoing pixel payload."""
    if header.bus != bus or header.device != device:return None
    incoming = bool(header.endpoint & 0x80)
    result = {'time_s':header.seconds+header.microseconds/1e6, 'event':header.event.decode('ascii','replace'),
        'transfer':int(header.transfer), 'endpoint':int(header.endpoint), 'status':int(header.status),
        'length':int(header.length), 'data_available':header.data_flag==b'\0'}
    if incoming and header.event == b'C' and result['data_available']:
        result['in_prefix_hex'] = payload[:64].hex()
    elif not incoming and header.event == b'S' and header.transfer == 3:
        if len(payload)>=8 and payload[:3] in (b'\xca\xef\x69',b'\xd0\xef\x69'):
            result['overlay_command'] = payload[0]
            result['argument'] = int.from_bytes(payload[3:7],'big')
    if header.transfer == 2 and header.event == b'S' and header.setup_flag == b'\0':
        result['setup_hex'] = bytes(header.setup).hex()
    return result


def capture(sysfs, output, duration=180):
    if type(duration) not in (int,float) or not 1<=duration<=600:raise ValueError('Capture duration must be 1–600 seconds.')
    sysfs = Path(sysfs).resolve(strict=True)
    if Path('/sys') not in sysfs.parents:raise ValueError('Choose a USB sysfs device below /sys.')
    vid = (sysfs/'idVendor').read_text().strip().lower();pid = (sysfs/'idProduct').read_text().strip().lower()
    serial = (sysfs/'serial').read_text().strip()
    if (vid,pid) not in {('1d6b','0121'),('1d6b','0106'),('0525','a4a7')} or serial!='20080411':
        raise ValueError('The selected endpoint is not an identified awake Lumi panel.')
    bus, device = int((sysfs/'busnum').read_text()), int((sysfs/'devnum').read_text())
    assert ctypes.sizeof(Header)==64
    argument_size = ctypes.sizeof(GetArg)
    getx = 0x40000000 | argument_size<<16 | 0x92<<8 | 10
    stats_ioctl, ring_ioctl = 0x80089203, 0x9204
    monitor = os.open(f'/dev/usbmon{bus}',os.O_RDONLY|os.O_NONBLOCK|os.O_CLOEXEC)
    output_fd = None;started=time.monotonic();used=0;events=0;discarded=0;dropped=0;limit=False
    ids = {};next_id=0;queued=0
    header = Header();data = (ctypes.c_ubyte*64)()
    arg = GetArg(ctypes.addressof(header),ctypes.addressof(data),64)
    request = ctypes.string_at(ctypes.addressof(arg),argument_size)
    def stats():
        nonlocal queued,dropped
        buffer = bytearray(8);fcntl.ioctl(monitor,stats_ioctl,buffer,True)
        queued, lost = struct.unpack('II',buffer);dropped += lost
    try:
        fcntl.ioctl(monitor,ring_ioctl,8*1024*1024)
        output_fd = os.open(output,os.O_WRONLY|os.O_CREAT|os.O_EXCL|os.O_CLOEXEC|os.O_NOFOLLOW,0o600)
        if os.geteuid()==0 and os.environ.get('SUDO_UID','').isdecimal():
            os.fchown(output_fd,int(os.environ['SUDO_UID']),int(os.environ['SUDO_GID']))
        with os.fdopen(output_fd,'w') as stream:
            output_fd=None
            def write(row):
                nonlocal used
                line=json.dumps(row,allow_nan=False)+'\n';used+=len(line.encode())
                stream.write(line)
            write({'type':'header','bus':bus,'device':device,'vendor':vid,'product':pid,'duration_s':duration,
                   'started_time_s':time.time(),'scope':'Only identified LCD events; IN prefixes max 64 bytes; outgoing pixels omitted.',
                   'source':'Linux usbmon HCD events; not independent physical-wire proof'})
            stats()
            deadline=started+duration
            while time.monotonic()<deadline:
                if used>=64*1024*1024 or events>=300000:limit=True;break
                if not select.select([monitor],[],[],min(.25,max(0,deadline-time.monotonic())))[0]:continue
                try:fcntl.ioctl(monitor,getx,request)
                except OSError as exc:
                    if exc.errno in (errno.EAGAIN,errno.EINTR):continue
                    raise
                row = record(header,bytes(data[:min(64,header.captured)]),bus,device)
                if row is None:discarded+=1;continue
                key=int(header.id)
                if key not in ids:
                    next_id+=1;ids[key]=next_id
                row['urb']=ids[key]
                if header.event in (b'C',b'E'):ids.pop(key,None)
                if len(ids)>4096:raise ValueError('Too many outstanding LCD URBs; stopping bounded capture.')
                write({'type':'event',**row});events+=1
                if events%2048==0:stats();stream.flush()
            stats()
            usage=resource.getrusage(resource.RUSAGE_SELF)
            summary={'type':'summary','elapsed_s':time.monotonic()-started,'lcd_events':events,
                'discarded_other_events':discarded,'dropped_events':dropped,'queued_at_stop':queued,
                'limit_reached':limit,'completed':not limit,'cpu_s':usage.ru_utime+usage.ru_stime,
                'finished_time_s':time.time()}
            write(summary);stream.flush()
            return summary
    finally:
        if output_fd is not None:os.close(output_fd)
        os.close(monitor)


def main():
    parser=argparse.ArgumentParser(description=__doc__)
    parser.add_argument('--sysfs-device',required=True);parser.add_argument('--output',required=True)
    parser.add_argument('--duration',type=float,default=180)
    args=parser.parse_args()
    print(json.dumps(capture(args.sysfs_device,args.output,args.duration)),flush=True)


if __name__=='__main__':main()
