"""P9 · Reines Modell für die getrennte r20-Statusleitung. Keine E/A."""
from dataclasses import dataclass

GRUSS_STATUS = (0, 5, 1, 1, 0, 1, 0, 0)
GRUSS_ARBEIT = (0, 5, 1, 1, 0, 0, 0, 0)


@dataclass
class Anzeige:
    generation: int = 0
    sitzung: int = 0
    offen: int | None = None
    ursprung: int = 0
    stand: str | None = None
    bis: int = 0
    abgleich: bool = False

    def verwerfen(self):
        self.sitzung = 0
        self.stand = None
        self.bis = 0
        self.abgleich = self.offen is not None

    def vormerken(self, auftrag, ursprung):
        if self.offen is not None or auftrag <= 0 or ursprung <= 0:
            raise ValueError("Keine eindeutige neue Zuordnung")
        self.offen, self.ursprung = auftrag, ursprung
        self.stand, self.abgleich = None, True

    def verbinden(self, antwort, jetzt=0):
        self.verwerfen()
        if len(antwort) != 8:
            return False
        g, s = antwort[2:4]
        if g <= 0 or s <= 0 or antwort != (0, 5, g, s, 1, 1, 0, 1):
            return False
        self.generation, self.sitzung = g, s
        self.bis = jetzt
        return True

    def anfrage(self, client):
        if not self.sitzung or client <= 0:
            raise ValueError("Keine gültige Statusleitung oder Clientkennung")
        return (20, client, self.offen or 0, 0, 0, 0, 0, 0)

    def meldung(self, generation, sitzung, auftrag, farbe, jetzt, ttl):
        # Die Zuordnung stammt aus dem offenen Aufruf, nicht aus Zusatzfeldern.
        if not self.sitzung or (generation, sitzung) != (self.generation, self.sitzung):
            return
        if auftrag != self.offen:
            return
        if not 0 < ttl <= 5000 or farbe not in ('rot', 'gelb', 'grün', 'blau'):
            self.verwerfen()
            return
        if (farbe == 'blau' and not self.offen) or (farbe == 'grün' and self.offen):
            self.verwerfen()
            return
        self.stand, self.bis = farbe, jetzt + ttl
        self.abgleich = bool(self.offen and farbe == 'rot')

    def leuchte(self, jetzt):
        if self.abgleich or self.stand == 'rot':
            return 'rot'
        if self.stand and jetzt < self.bis:
            return self.stand
        return 'rot' if self.offen or not self.sitzung or jetzt >= self.bis + 30000 else 'gelb'


if __name__ == '__main__':
    a = Anzeige()
    for falsch in [(0, 5, 3, 5, 1, 0, 0, 0), (0, 5, 3, 5, 1, 1, 0, 0),
                   (0, 5, 0, 5, 1, 1, 0, 1), (0, 5, 3, 0, 1, 1, 0, 1)]:
        assert not a.verbinden(falsch)
    assert a.verbinden((0, 5, 3, 5, 1, 1, 0, 1))
    assert a.anfrage(7)[:3] == (20, 7, 0)
    a.meldung(3, 5, None, 'grün', 100, 5000)
    assert [a.leuchte(t) for t in (5099, 5100, 35100)] == ['grün', 'gelb', 'rot']
    a.vormerken(9, 111)
    assert a.leuchte(35000) == 'rot'
    a.meldung(3, 5, 9, 'blau', 36000, 5000)
    assert a.leuchte(36001) == 'blau'
    assert a.verbinden((0, 5, 4, 6, 1, 1, 0, 1))
    assert a.anfrage(7)[:3] == (20, 7, 9)
    a.meldung(3, 5, 9, 'blau', 36002, 5000)
    a.meldung(4, 6, None, 'grün', 36003, 5000)
    assert a.leuchte(36004) == 'rot'
    a.meldung(4, 6, 9, 'blau', 36005, 5000)
    assert a.leuchte(36006) == 'blau'
    a.verwerfen()
    assert a.leuchte(36007) == 'rot'
    assert (a.offen, a.ursprung) == (9, 111)
    print('Statusmodus, Fristen, Generation und Ursprung OK')
