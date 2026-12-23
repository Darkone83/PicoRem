#!/usr/bin/env python3
"""Create PicoRem's board-specific browser update package from the SDK .bin."""
import argparse
import os
import tempfile
from pathlib import Path
import struct
import zlib

BASE=0x10000000
STAGE=0x481000
MAX=0x17f000
IDENTITY=b'PICOREM-IMAGE-V1'+struct.pack('<4I',1,1,MAX,STAGE)

def boot_crc(data):
    s=0xffffffff
    for b in data[:252]:
        s^=b<<24
        for _ in range(8):s=((s<<1)^ (0x04c11db7 if s&0x80000000 else 0))&0xffffffff
    return s

def package(image):
    if not 512<=len(image)<=MAX:raise ValueError(f'Firmware must be 512–{MAX} bytes (SDK .bin)')
    if boot_crc(image)!=struct.unpack_from('<I',image,252)[0]:raise ValueError('Invalid RP2040 boot2 checksum')
    sp,reset=struct.unpack_from('<II',image,256)
    if sp&7 or not 0x20000000<sp<=0x20042000:raise ValueError('Invalid initial stack')
    if not reset&1 or not BASE+264<=reset&~1<BASE+len(image):raise ValueError('Invalid reset vector')
    if IDENTITY not in image[264:]:raise ValueError('Missing PicoRem firmware/layout identity. Build the update-enabled firmware first.')
    header=bytearray(64);header[:8]=b'PICOREM1'
    struct.pack_into('<7I',header,8,1,1,1,len(image),zlib.crc32(image),BASE,0)
    struct.pack_into('<I',header,32,zlib.crc32(header))
    return bytes(header)+image

def main():
    p=argparse.ArgumentParser(description=__doc__);p.add_argument('--input',type=Path,required=True);p.add_argument('--output',type=Path,required=True)
    args=p.parse_args()
    temp=None
    try:
        if args.input.resolve()==args.output.resolve():
            p.error('Input and output must be different files')
        # Never leave a previous .pru looking like the result of a failed build.
        args.output.unlink(missing_ok=True)
        data=package(args.input.read_bytes())
        with tempfile.NamedTemporaryFile(dir=args.output.parent,prefix=args.output.name+'.',suffix='.tmp',delete=False) as f:
            temp=Path(f.name);f.write(data)
        os.replace(temp,args.output)
    except (OSError,ValueError) as e:
        if temp is not None:temp.unlink(missing_ok=True)
        p.exit(1,f'Cannot package firmware: {e}\n')
    print(f'{args.output}: {len(data)-64} firmware bytes')

if __name__=='__main__':main()
