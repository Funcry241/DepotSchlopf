"""Reines P9-Modell für den nächsten Schritt, ohne Gerätezugriff oder Schreibfunktion."""
from dataclasses import dataclass,replace

@dataclass(frozen=True)
class Stand:
    an:bool=True
    offen:bool=True
    geklaert:bool=True
    aktiv:bool=False
    start_bestaetigt:bool=True
    gesund:bool=True
    frist_ok:bool=True
    gesichert:bool=True
    abbau_ok:bool=True
    folge:bool=True
    gleiches_modell:bool=True
    verbraucht_ms:int=0
    rest_ms:int=220000
    max_paket_ms:int=92000
    bereits_begonnen:bool=False
    adapter_ok:bool=True
    antwort:int|None=None
    fenster_ms:int=0
    seit_anfrage_ms:int=0
    trennbar:bool=True
    speicherkonflikt_moeglich:bool=True
    ziel_ms:int|None=None

def naechster(s):
    if not s.adapter_ok:
        return 'kontrolliert stoppen' if s.aktiv else 'sperren und gezielt abgleichen'
    if s.aktiv:
        if not (s.gesund and s.frist_ok and s.geklaert and s.start_bestaetigt):
            return 'kontrolliert stoppen'
        return 'nur aktuellen Schritt beenden'
    if not (s.geklaert and s.abbau_ok and s.gesichert):
        return 'sperren und gezielt abgleichen'
    if not s.offen:
        if not s.an:return 'bisheriger lokaler Weg'
        if not s.folge or not s.gesund or not s.frist_ok or s.rest_ms<=s.max_paket_ms:return 'verschieben'
        return 'neue Kennung vor Versand sichern'
    if (not s.an or not s.folge or not s.gesund or not s.gleiches_modell
        or not s.frist_ok or s.rest_ms<=s.max_paket_ms):
        return 'geordnet abschliessen'
    if s.antwort is not None:
        if s.bereits_begonnen:return "sperren und gezielt abgleichen"
        if s.antwort in (2,3,4):return 'geordnet abschliessen'
        if s.antwort!=0:return 'sperren und gezielt abgleichen'
        if s.fenster_ms-s.seit_anfrage_ms<s.max_paket_ms:return 'geordnet abschliessen'
        return 'genau einmal beginnen'
    if s.trennbar and s.speicherkonflikt_moeglich and s.verbraucht_ms>0:
        if s.ziel_ms is None or s.verbraucht_ms+s.max_paket_ms>s.ziel_ms:
            return 'geordnet abschliessen'
    return 'Schritt 23 anfragen'

def ausgang(anzahl_gesicherter_ergebnisse,abbruch=False):
    if anzahl_gesicherter_ergebnisse>0:return 2
    return 0 if abbruch else 1

if __name__=='__main__':
    s=Stand()
    tests=[
    ('sperren und gezielt abgleichen',dict(adapter_ok=False,antwort=0,fenster_ms=93000)),
    ('sperren und gezielt abgleichen',dict(adapter_ok=False,antwort=2)),
    ('kontrolliert stoppen',dict(adapter_ok=False,aktiv=True)),
    ('bisheriger lokaler Weg',dict(an=False,offen=False)),
    ('sperren und gezielt abgleichen',dict(an=False,geklaert=False)),
    ('sperren und gezielt abgleichen',dict(gesichert=False)),
    ('sperren und gezielt abgleichen',dict(abbau_ok=False)),
    ('kontrolliert stoppen',dict(aktiv=True,start_bestaetigt=False)),
    ('kontrolliert stoppen',dict(aktiv=True,gesund=False)),
    ('kontrolliert stoppen',dict(aktiv=True,frist_ok=False)),
    ('nur aktuellen Schritt beenden',dict(aktiv=True,an=False)),
    ('nur aktuellen Schritt beenden',dict(aktiv=True,verbraucht_ms=150000,ziel_ms=100000)),
    ('geordnet abschliessen',dict(an=False)),
    ('geordnet abschliessen',dict(folge=False)),
    ('geordnet abschliessen',dict(gleiches_modell=False)),
    ('geordnet abschliessen',dict(rest_ms=92000)),
    ('geordnet abschliessen',dict(verbraucht_ms=1)),
    ('geordnet abschliessen',dict(ziel_ms=145,verbraucht_ms=116,max_paket_ms=30)),
    ('Schritt 23 anfragen',dict(ziel_ms=145,verbraucht_ms=115,max_paket_ms=30)),
    ('Schritt 23 anfragen',dict(verbraucht_ms=116,trennbar=False)),
    ('Schritt 23 anfragen',dict(verbraucht_ms=116,speicherkonflikt_moeglich=False)),
    ('geordnet abschliessen',dict(antwort=0,fenster_ms=92000,seit_anfrage_ms=1)),
    ('genau einmal beginnen',dict(antwort=0,fenster_ms=93000,seit_anfrage_ms=1000)),
    ('sperren und gezielt abgleichen',dict(antwort=5)),
    ('neue Kennung vor Versand sichern',dict(offen=False)),
    ('verschieben',dict(offen=False,rest_ms=90000)),
    ('sperren und gezielt abgleichen',dict(bereits_begonnen=True,antwort=0,fenster_ms=93000)),
    *[('geordnet abschliessen',dict(antwort=i)) for i in [2,3,4]]]
    for soll,args in tests:
        assert naechster(replace(s,**args))==soll,args
    assert ausgang(0)==1
    assert ausgang(1)==2
    assert ausgang(0,True)==0
    print(len(tests),'Entscheidungen und 3 Ergebnisfälle OK')
