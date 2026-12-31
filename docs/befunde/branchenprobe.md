# Vom Chipengpass zum Kupferengpass

In dieser künstlichen Probe zu [#672](https://github.com/Funcry241/DepotSchlopf/issues/672)
verfehlt das Lieferkettenmuster den neuen Fall. Es schätzt die Chance, EUNL
über drei Monate zu schlagen, auf 60 %. Der einfache Vergleich über alle
Risiken ergibt 50 %. Der Kabelhersteller bleibt 400 Basispunkte hinter EUNL.

## Was vor dem 1. September feststeht

Alle Daten gelten für 2026. Die Kennungen dienen nur als Platzhalter.
Drei erfundene Elektronikhersteller melden knappe Chips. A und C können
Mehrkosten weitergeben. Bei B binden Festpreise den Hersteller, der trotz
Engpass hinter EUNL bleibt. Die gemeinsame Regel lautet „Lieferkette,
prüfen, bei Widerlegung meiden“. Das Gegenbeispiel B zählt mit.

| Beleg | Start bis Ziel | Schluss bei Start 100 | EUNL | Verwendung |
| --- | --- | ---: | ---: | --- |
| 1 · A | 02.03. bis 02.06. | 106 | 102 | Muster und Basis |
| 2 · B | 04.02. bis 04.05. | 98 | 102 | Muster und Basis |
| 3 · C | 02.01. bis 02.04. | 104 | 102 | Muster und Basis |
| 4 · Zinsrisiko | 02.04. bis 02.07. | 99 | 102 | Nur Basis |
| 5 · Zielunternehmen | 02.04. bis 02.07. | 108 | 102 | Eigene Historie ausgeschlossen |
| 6 · weiterer Lieferfall | 04.05. bis 04.08. | fehlt | 102 | Ergebnis offen |

Am 31. August meldet ein Kabelhersteller knappes Kupfer. Wie bei den
Chips fehlt kurzfristig Ersatz. Eine Preisklausel spricht für Übertragung.
Dagegen spricht, dass sie erst bei Neuaufträgen greift. Bleiben Altaufträge
bestimmend, trägt der Hersteller die Mehrkosten selbst. Vorab gilt für
den 1. September bis 1. Dezember allein der strikte Kursvergleich mit EUNL.
Ein Gleichstand zählt als Misserfolg.

Ohne C gibt es nur zwei passende Werte und keinen Tipp. Mit C ergeben
zwei Erfolge aus drei Fällen nach Glättung (2 + 1) / (3 + 2). Die Basis
nimmt den Zinsfall hinzu und kommt auf (2 + 1) / (4 + 2). Der Zielwert
und der offene Fall gehen in keine der beiden Rechnungen ein.

## Späterer Vergleich

Am 1. Dezember steht der Kabelhersteller bei 98 und EUNL bei 102,
jeweils von 100 aus. Der quadratische Fehler in Prozentpunkten beträgt
3 600 für das Muster und 2 500 für die Basis. In diesem Fall ist die
Basis besser. Die Kurse allein erklären die Ursache des Rückstands nicht.

## Lokal wiederholen

Im Projektstamm mit Bash und der Projektversion von Rust ausführen.
Der Block nutzt die Bibliothek depot_sim und bindet die unveränderte
Musterwahl aus dem Dienst ein. Er liest kein Betriebsjournal.

```bash
(
set -eu
tmp=$(mktemp -d)
trap 'rm -rf "$tmp"' EXIT
cargo build --locked --target-dir "$tmp" -p depot_kern -p depot_sim -p depot_lage
lib="$tmp/debug"
rustc --edition=2024 -L "dependency=$lib/deps" -o "$tmp/probe" \
  --extern depot_kern="$lib/libdepot_kern.rlib" \
  --extern depot_sim="$lib/libdepot_sim.rlib" \
  --extern depot_lage="$lib/libdepot_lage.rlib" - <<'RS'
#[allow(dead_code)]
#[path = "crates/depot_dienst/src/lokale_ki/muster/lernen.rs"]
mod muster;
use depot_kern::{Cent, Datum, Isin};
use depot_sim::vergleichsrechnung::rendite_bp;
use muster::{Fall, Regel, lernen, fehler};

fn bp(ende: i64) -> i64 {
    rendite_bp(Cent(10_000), Cent(ende)).unwrap()
}

fn main() {
    let [a,b,c,zins,ziel,offen] = [
        "DE0006231004", "DE000BASF111", "DE0007236101",
        "DE0008404005", "GB0007188757", "DE0007164600"
    ].map(|s| Isin::neu(s).unwrap());
    let tag = |m,t| Datum::neu(2026,m,t).unwrap();
    let regel = Regel { risiko: "Lieferkette", plan: "prüfen", dann: "meiden" };
    let alt = |nr, isin, m: u8, d, kurs: Option<i64>| Fall {
        nr, isin, start: tag(m,d), ziel: tag(m+3,d), monate: 3,
        regel: Some(regel), besser: kurs.map(|k| bp(k) > bp(10200))
    };
    let neu = Fall { nr: 7, isin: &ziel, start: tag(9,1), ziel: tag(12,1),
                     monate: 3, regel: Some(regel), besser: None };
    let mut daten = vec![
        alt(6,&offen,5,4,None), alt(5,&ziel,4,2,Some(10800)),
        Fall { regel: Some(Regel { risiko: "Zins", ..regel }),
               ..alt(4,&zins,4,2,Some(9900)) },
        alt(1,&a,3,2,Some(10600)), alt(2,&b,2,4,Some(9800))
    ];
    let stichtag = tag(8,31);
    assert!(lernen(&neu,&daten,stichtag).is_none());
    daten.push(alt(3,&c,1,2,Some(10400)));
    let t = lernen(&neu,&daten,stichtag).unwrap();
    assert_eq!((t.chance,t.basis),(60,50));
    println!("Vorher {} % / {} %\n{}", t.chance,t.basis,t.grund);

    let abstand = bp(9800) - bp(10200);
    let ergebnis = (abstand,fehler(t.chance,abstand>0),fehler(t.basis,abstand>0));
    assert_eq!(ergebnis,(-400,3600,2500));
    println!("Nachher (Abstand in bp, Fehler Muster, Fehler Basis) {ergebnis:?}");
}
RS
"$tmp/probe"
)
```

## Was die Probe nicht belegt

Die Branchen und Texte sind von Hand zugeordnet. Die Funktion vergleicht
Regeln und verschiedene ISINs. Sie erkennt weder Branchen noch Vertragsklauseln.
Die Reihenfolge im Programm fixiert den Tipp vor der Auswertung. Sie ersetzt
keinen unabhängigen Zeitbeleg, keine Speicherung über Neustarts und keinen
Lauf mit echten Nachrichten. Es gibt weder Modelltraining noch einen Nachweis
für Prognosegüte oder Mehrwert nach Kosten. [Rangbelege gehören zu #325](https://github.com/Funcry241/DepotSchlopf/issues/325).
