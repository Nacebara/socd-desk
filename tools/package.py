"""Reproducible ZIP metadata for a given executable and documentation."""
from pathlib import Path
from zipfile import ZipFile, ZipInfo, ZIP_DEFLATED
import hashlib
import sys
out = Path('delivery')
out.mkdir(exist_ok=True)
signed = sys.argv[1:] == ['--signed']
name = 'SOCD-Desk-0.5.0-' + ('signed' if signed else 'unsigned') + '-Windows-x64.zip'
with ZipFile(out / name, 'w') as archive:
    for item in ('socd-desk.exe', 'README-RU.md', 'README-EN.md', 'LICENSE.txt', 'CHANGELOG.md'):
        info = ZipInfo(item)
        info.compress_type = ZIP_DEFLATED
        info.external_attr = 0o644 << 16
        data = Path(item).read_bytes()
        if signed and item.startswith('README-'):
            data = data.decode('utf-8').replace('Эта сборка без подписи Authenticode.', 'Эта сборка подписана Authenticode.').replace('This package is unsigned.', 'This executable is Authenticode-signed.').encode()
        archive.writestr(info, data)
(out / 'SHA256SUMS.txt').write_text(''.join(f'{hashlib.sha256(p.read_bytes()).hexdigest()}  {p.name}\n' for p in (out/name, Path('socd-desk.exe'))), encoding='ascii')
