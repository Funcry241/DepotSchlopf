import subprocess as sp,os,pathlib as pl,shutil,tempfile
exe=next(f for f in pl.Path('target/debug/deps').glob('loopback-*') if f.suffix=='')
for case,line in [('auftragslauf::kauf_und_verkauf_bis_zum_journal','auftragslauf.rs:291'),('signierter_versuch_sendet_einmal_an_loopback_und_verriegelt_nach_abbruch','mod.rs:534')]:
 for mode in ['missing','deleted','denied','lookup']:
  with tempfile.TemporaryDirectory(dir=os.getcwd()) as tmp:
   path=tmp+'/test'
   shutil.copy(exe,path)
   r=sp.run([path,'--exact','echt::'+case],env=dict(os.environ,PROBE=mode,COPY_PATH=path,LD_PRELOAD=os.path.abspath('probe.so'),TMPDIR=tmp),stdout=sp.PIPE,stderr=sp.STDOUT,text=True,timeout=20)
   s=r.stdout
   print(mode,r.returncode,[x for x in s.splitlines() if 'Diagnose' in x or 'panicked' in x or 'NichtGesendet' in x],flush=True)
   open(mode+line.split('.')[0]+'.log','w').write(s)
   assert r.returncode==101 and line in s and 'NichtGesendet(KeineAntwort)' in s and s.count('[Diagnose 2320]')==1 and {'missing':'.missing vorhanden=false: NotFound os=Some(2)','deleted':'(deleted) vorhanden=false: NotFound os=Some(2)','denied':'vorhanden=true: PermissionDenied os=Some(13)','lookup':'current_exe: PermissionDenied os=Some(13)'}[mode] in s,s[-900:]
