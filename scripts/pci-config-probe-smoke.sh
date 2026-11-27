#!/usr/bin/env bash
set -euo pipefail
repo_root=$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd)
log_ok() {
    python3 - "$1" <<'PY'
from pathlib import Path
import re, sys
s=Path(sys.argv[1]).read_text()
assert not re.search(r'panic|: FAIL',s,re.I)
assert s.count('[FERBER_TEST] iommu_readiness: BLOCKED')==1
assert len(re.findall(r'^\[FERBER_TEST\]',s,re.M))==2
assert s.count('[rootcfg] 0000:00:00.0 ECAM ')==1
offsets=['000','008','00c','02c','100','108','10c','200']
missing=False
grid={}
for stage in ['UEFI-PCI','UEFI-ECAM','KERNEL-ECAM']:
    head=f'[rootcfg] {stage}  sweep A: byte word dword | sweep B: byte word dword\n'
    assert s.count(head)==1
    rows=s.split(head)[1].splitlines()[:8]
    for i,(offset,row) in enumerate(zip(offsets,rows)):
        fields=row.split()
        assert len(fields)==7 and fields[0]==offset
        assert all(re.fullmatch(r'[0-9a-f]{8}|--------',x) for x in fields[1:])
        if stage=='KERNEL-ECAM' or stage=='UEFI-PCI' and i<4:
            assert '--------' not in fields
        missing |= '--------' in fields
        grid[stage,i]=[None if x=='--------' else int(x,16) for x in fields[1:]]
    assert len(rows)==8
def agree(values):
    values=[v for v in values if v is not None]
    return len(set(values))<=1
for i in range(8):
    for stage in ['UEFI-PCI','UEFI-ECAM','KERNEL-ECAM']:
        row=grid[stage,i]
        assert agree(row[:3]) and agree(row[3:])
        assert all(agree([row[w],row[w+3]]) for w in range(3))
    for a,b in [('UEFI-PCI','UEFI-ECAM'),('UEFI-ECAM','KERNEL-ECAM')]:
        assert all(agree(pair) for pair in zip(grid[a,i],grid[b,i]))
assert s.count(f'[rootcfg] incomplete={str(missing).lower()} width=false path=false stage=false unstable=false')==1
marker='INCOMPLETE' if missing else 'PASS'
assert s.count(f'[FERBER_TEST] rootcfg_capture: {marker}\n')==1
PY
}
if [[ ${1:-} == --self-test ]]; then
    trial=$(mktemp -d /tmp/ferber-rootcfg-log.XXXXXX)
    trap 'rm -rf -- "$trial"' EXIT
    python3 - "$trial/good" <<'PY'
from pathlib import Path
import sys
s='[rootcfg] 0000:00:00.0 ECAM 0xe0000000; no register writes\n'
for stage in ['UEFI-PCI','UEFI-ECAM','KERNEL-ECAM']:
    s+=f'[rootcfg] {stage}  sweep A: byte word dword | sweep B: byte word dword\n'
    for at in ['000','008','00c','02c','100','108','10c','200']: s+=at+' '+'00000000 '*6+'\n'
s+='[rootcfg] incomplete=false width=false path=false stage=false unstable=false\n[FERBER_TEST] rootcfg_capture: PASS\n[FERBER_TEST] iommu_readiness: BLOCKED\n'
Path(sys.argv[1]).write_text(s)
PY
    log_ok "$trial/good"
    python3 - "$trial/good" "$trial/incomplete" <<'PY'
from pathlib import Path
import sys
s=Path(sys.argv[1]).read_text()
head='[rootcfg] UEFI-ECAM  sweep A: byte word dword | sweep B: byte word dword\n'
a,b=s.split(head)
s=a+head+b.replace('00000000','--------',1)
Path(sys.argv[2]).write_text(s.replace('incomplete=false','incomplete=true').replace('rootcfg_capture: PASS','rootcfg_capture: INCOMPLETE'))
PY
    log_ok "$trial/incomplete"
    sed '0,/00000000/s//deadbeef/' "$trial/good" >"$trial/bad"
    if log_ok "$trial/bad" 2>/dev/null; then exit 1; fi
    for bad in 'panic' '[FERBER_TEST] rootcfg_capture: PASS' '[FERBER_TEST] iommu_readiness: PASS'; do
        cp "$trial/good" "$trial/bad"
        printf '%s\n' "$bad" >>"$trial/bad"
        if log_ok "$trial/bad" 2>/dev/null; then exit 1; fi
    done
    sed 's/UEFI-ECAM/WRONG/' "$trial/good" >"$trial/bad"
    if log_ok "$trial/bad" 2>/dev/null; then exit 1; fi
    sed '0,/00000000/s//--------/' "$trial/good" >"$trial/bad"
    if log_ok "$trial/bad" 2>/dev/null; then exit 1; fi
    echo 'Root configuration log checks passed'
    exit
fi
[[ $# == 0 ]] || { echo 'usage: pci-config-probe-smoke.sh [--self-test]' >&2; exit 2; }
trial=$(mktemp -d /tmp/ferber-rootcfg-smoke.XXXXXX)
passed=0
trap 'if [[ $passed == 1 ]]; then rm -rf -- "$trial"; else echo "rootcfg logs retained in $trial" >&2; fi' EXIT
iso=$(bash "$repo_root/scripts/build-pci-config-probe.sh" qemu)
cp "${OVMF_VARS:-/usr/share/edk2/x64/OVMF_VARS.4m.fd}" "$trial/vars.fd"
status=0
timeout 15s "${QEMU_X86:-qemu-system-x86_64}" -machine q35,kernel-irqchip=off -m 512M -smp 1 \
    -drive "if=pflash,format=raw,unit=0,readonly=on,file=${OVMF_CODE:-/usr/share/edk2/x64/OVMF_CODE.4m.fd}" \
    -drive "if=pflash,format=raw,unit=1,file=$trial/vars.fd" -cdrom "$iso" -boot d \
    -vga std -display none -monitor none -serial "file:$trial/serial.log" -no-reboot \
    -debugcon "file:$trial/debug.log" -global isa-debugcon.iobase=0xe9 >"$trial/qemu.log" 2>&1 || status=$?
if [[ $status != 124 ]] || ! log_ok "$trial/debug.log"; then
    cat "$trial/qemu.log" "$trial/serial.log" "$trial/debug.log" >&2
    exit 1
fi
passed=1
echo 'Root configuration QEMU capture passed (unavailable paths remain explicit)'
