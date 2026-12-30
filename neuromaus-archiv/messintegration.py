import sys,contextlib,io,tempfile
from unittest.mock import patch
from pathlib import Path
sys.path.insert(0,'zeit/.github/scripts')
import pruefe_update_alt as m
zeiten='[Kodex] cargo fmt --all --check · Dauer: 12 ms\n[Kodex] cargo clippy --workspace --all-targets -- -D warnings · Dauer: 30 ms\n'+Path('messmini/lauf2').read_text()
for fall in ('ok','defekt','teil','geschlossen','beleg','falscher-stand','abbruch'):
 with tempfile.TemporaryDirectory() as d:
  root=Path(d)
  (root/'projekt').mkdir()
  (root/'debug').mkdir()
  (root/'debug/depotschlopf').touch()
  (root/'sperre').touch()
  def lauf(args,cwd,log,env):
   if fall=='abbruch': raise RuntimeError('Abbruch')
   if fall!='beleg': (cwd/'daten/update_offen.txt').touch()
   log.write_text('privat::warning::\n'+(zeiten if fall=='ok' else zeiten.replace("Vollmessung","defekt"))+('[Kodex] Teil 1/4\n' if fall=='teil' else '')+('[Kodex] Gate offen.\n' if fall!='geschlossen' else ''))
  out=io.StringIO()
  with patch.object(m,'lauf',lauf),patch.object(m,'git',lambda args,cwd,env:'alt' if fall=='falscher-stand' and cwd==root/'projekt' else 'neu'),patch.object(m,'laufender_dienst',lambda:contextlib.nullcontext(root/'sperre')),patch.object(m,'sperren',side_effect=BlockingIOError), contextlib.redirect_stdout(out):
   try: m.pruefe(root,root,root,True)
   except RuntimeError as err:
    assert fall not in ('ok','defekt'),err
    print(str(err),file=sys.stderr)
   else: assert fall in ('ok','defekt')
  s=out.getvalue()
  assert 'privat' not in s
  assert ('Alter Updater erfolgreich' in s)==(fall in ('ok','defekt'))
  if fall=='ok': assert 'Vorzeiten 2/2' in s and 'Programme parallel' in s
  if fall=='defekt': assert 'Innere Zeitmessung nicht verfügbar' in s
  print(fall,'OK')
