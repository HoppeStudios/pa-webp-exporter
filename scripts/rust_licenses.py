"""Collect dependency license notices for embedding in the standalone Rust release."""
from pathlib import Path
import json,subprocess
root=Path(__file__).resolve().parents[1]
metadata=json.loads(subprocess.run(['cargo','metadata','--manifest-path',str(root/'rust/Cargo.toml'),
    '--locked','--format-version','1','--filter-platform','x86_64-pc-windows-gnullvm'],
    capture_output=True,encoding='utf-8',check=True).stdout)
parts=['PA WebP Exporter - third-party licenses and notices\n',
       (root/'THIRD-PARTY-NOTICES.txt').read_text(encoding='utf-8')]
for path in sorted((root/'rust/assets').glob('*OFL.txt')):
    parts.append('\n'+path.name+'\n'+path.read_text(encoding='utf-8'))
for package in sorted(metadata['packages'],key=lambda p:p['name']):
    folder=Path(package['manifest_path']).parent
    parts.append('\n\n'+package['name']+' '+package['version']+'\nDeclared license: '+str(package.get('license'))+'\n')
    files=set()
    if package.get('license_file'):files.add(folder/package['license_file'])
    for pattern in ('LICENSE*','LICENCE*','COPYING*','NOTICE*','**/COPYING','**/LICENSE-MIT','**/LICENSE-APACHE'):
        files.update(p for p in folder.glob(pattern) if p.is_file())
    for path in sorted(files):
        if path.stat().st_size<250_000:
            parts.append('\n'+str(path.relative_to(folder))+'\n'+path.read_text(encoding='utf-8',errors='replace'))
compiler_notice=root/'.tools/llvm-mingw-20261117-ucrt-x86_64/LICENSE.txt'
if compiler_notice.exists():parts.append('\nLLVM-MinGW\n'+compiler_notice.read_text(encoding='utf-8',errors='replace'))
parts.append('\nRust standard library: Copyright The Rust Project Developers; MIT OR Apache-2.0.\n')
path=root/'rust/assets/THIRD_PARTY.txt'
path.write_text('\n'.join(parts),encoding='utf-8')
print(f'Embedded notices: {path.stat().st_size:,} bytes')
