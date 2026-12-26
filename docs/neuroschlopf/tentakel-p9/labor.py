import sys,shutil,tempfile,subprocess
from pathlib import Path
root=Path(__file__).resolve().parent
src=Path(sys.argv[1]).resolve()
assert 'version = "0.20.0"' in (src/'Cargo.toml').read_text()
with tempfile.TemporaryDirectory() as tmp:
 d=Path(tmp)/'r20'
 shutil.copytree(src,d,ignore=shutil.ignore_patterns('target','.git'))
 tests=d/'src'/'tentakel'/'tests.rs'
 shutil.copy(root/'vergleich20.rs',tests.parent)
 with tests.open('a') as f:f.write('\ninclude!("vergleich20.rs");\n')
 log=subprocess.check_output(['cargo','test','--release','--locked','--lib','vergleich20','--','--nocapture'],cwd=d,text=True)
 assert log.count('DATA,')==120
 Path('Labor.log').write_text(log)
