from pathlib import Path
from statistics import median
import csv
groups={}
for l in Path('Labor.log').read_text().splitlines():
 if not l.startswith('DATA,'):continue
 m,n,size,count,b,t,loads,a1,b1,gap,done=map(int,l.split(',')[1:])
 assert m in range(2) and n in range(20) and (size,count) in [(3000,2),(6000,2),(6000,4)]
 assert 0<b<done<=t and ((count==2 and gap==0) or (count==4 and 0<gap<done))
 assert loads == count//2+3
 assert a1>=loads-count//2 and b1>=count//2
 group=groups.setdefault((size,count,m),{})
 assert n not in group
 group[n]=[a1,b1,a1+b1-loads,loads,b/1000,gap/1000,done/1000,t/1000]
assert len(groups)==6 and all(len(g)==20 for g in groups.values())
def fmt(xs):
 return [round(median(xs),2),round(sorted(xs)[18],2)]
labels=['A Anfragen','B Anfragen','Absagen gesamt','Ladungen','B Start ms','B Lücke ms','B fertig ms','Gesamt ms']
modes=['Fest','Gestaffelt']
with open('Vergleich.csv','w',encoding='utf-8-sig',newline='') as f,open('Differenzen.csv','w',encoding='utf-8-sig',newline='') as d:
 w=csv.writer(f,delimiter=';',lineterminator='\n')
 diff=csv.writer(d,delimiter=';',lineterminator='\n')
 w.writerow(['MiB','Pakete B','Variante']+[l+' '+k for l in labels for k in ['Median','p95']])
 diff.writerow(['MiB','Pakete B','Variante','Runde']+['Delta '+x for x in labels])
 for (size,count,m),rows in sorted(groups.items()):
  head=[size,count,modes[m]]
  vals=[v for col in zip(*rows.values()) for v in fmt(col)]
  print(size,count,m,*vals)
  w.writerow(head+vals)
  if m:
   for n,r in sorted(rows.items()):
    diff.writerow(head+[n]+[round(x-y,3) for x,y in zip(r,groups[size,count,0][n])])
