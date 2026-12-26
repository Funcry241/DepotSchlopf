"""Entscheidungen für TENTAKEL 1.1.0 r21. Keine I/O und keine eigene Warteschleife."""
from dataclasses import dataclass,replace
from entscheidung import Stand,naechster

@dataclass(frozen=True)
class Platz:
    absagen:int=0
    wartet_bis:int=0
    phase:str='frei'
    benutzt:frozenset=frozenset()
    kennung:int=0

    def takt(self):
        return min(40,10*(1+self.absagen))

    def anfragen(self,id,jetzt,rest,bedarf,an=True,abbruch=False):
        if self.phase!='frei' or not an or abbruch or jetzt<self.wartet_bis or not 0<bedarf<rest:
            return self,None
        if id in self.benutzt or not 0<id<2**64:
            raise ValueError('Kennung verbraucht oder ungültig')
        return replace(self,phase='gesendet',kennung=id,benutzt=self.benutzt|{id}),(id,self.takt())

    def antwort21(self,id,code,jetzt,rest,bedarf,*,adapter_ok):
        if self.phase!='gesendet' or id!=self.kennung:return self
        # Nur der r21-Adapter prüft die Rohantwort. Auch Code 2 allein reicht nicht.
        if not adapter_ok:return replace(self,phase='abgleichen')
        if code==0:return replace(self,phase='belegt',absagen=0,wartet_bis=0)
        if code==2 and bedarf>0 and rest>bedarf+self.takt():
            return replace(self,phase='frei',absagen=self.absagen+1,wartet_bis=jetzt+self.takt())
        if code in (2,4):return replace(self,phase='verschoben')
        return replace(self,phase='abgleichen')

    def neustart(self):
        return replace(self,phase='abgleichen') if self.phase in ('gesendet','belegt') else self

if __name__=='__main__':
    p=Platz()
    for i,delay in enumerate([10,20,30,40,40],1):
        now=p.wartet_bis
        p,msg=p.anfragen(i,now,1000,100)
        assert msg==(i,delay)
        assert p.anfragen(80,now,1000,100)[1] is None
        assert p.antwort21(88,0,now,1000,100,adapter_ok=True)==p
        for rohcode in (0,2,4,None):
            unklar=p.antwort21(i,rohcode,now,1000,100,adapter_ok=False)
            assert unklar.phase=='abgleichen' and unklar.kennung==i
            assert unklar.anfragen(80,now+100,1000,100)[1] is None
        assert p.neustart().phase=='abgleichen'
        assert p.antwort21(i,2,now,delay+100,100,adapter_ok=True).phase=='verschoben'
        for code in (None,1,3,5,9):
            assert p.antwort21(i,code,now,1000,100,adapter_ok=True).phase=='abgleichen'
        assert p.antwort21(i,4,now,1000,100,adapter_ok=True).phase=='verschoben'
        p=p.antwort21(i,2,now,1000,100,adapter_ok=True)
        assert p.wartet_bis==now+delay
        assert p.anfragen(80,p.wartet_bis-1,1000,100)[1] is None
        for on,stop in [(False,False),(True,True)]:
            assert p.anfragen(80,p.wartet_bis,1000,100,on,stop)[1] is None
        try:p.anfragen(i,p.wartet_bis,1000,100)
        except ValueError:pass
        else:raise AssertionError
    p,msg=p.anfragen(99,200,1000,100)
    p=p.antwort21(99,0,201,999,100,adapter_ok=True)
    assert p.takt()==10 and p.phase=='belegt'
    assert p.neustart().phase=='abgleichen'
    assert p.anfragen(100,300,800,100)[1] is None
    for phase in (23,24,25):
        s=Stand(geklaert=False,bereits_begonnen=phase>=24)
        assert naechster(s)=='sperren und gezielt abgleichen'
    print('Platz, Takt, Frist, Kennungen, Abbruch und Wiederanlauf OK')
