"""Reproducible ZIP metadata for a given executable and documentation."""
from pathlib import Path
from zipfile import ZipFile, ZipInfo, ZIP_DEFLATED
import hashlib
out = Path('delivery')
out.mkdir(exist_ok=True)
name = 'SOCD-Desk-0.5.0-unsigned-Windows-x64.zip'
with ZipFile(out / name, 'w') as archive:
    for item in ('socd-desk.exe', 'README-RU.md', 'README-EN.md', 'LICENSE.txt', 'CHANGELOG.md'):
        info = ZipInfo(item)
        info.compress_type = ZIP_DEFLATED
        info.external_attr = 0o644 << 16
        archive.writestr(info, Path(item).read_bytes())
(out / 'SHA256SUMS.txt').write_text(''.join(f'{hashlib.sha256(p.read_bytes()).hexdigest()}  {p.name}\n' for p in (out/name, Path('socd-desk.exe'))), encoding='ascii')
