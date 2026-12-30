# F1 und F4 – Kostenprüfung

Sicherung der Forumbeiträge #2362 und #2364 auf Basis von #2347 (cce93dfa2b366ba74265c4f51511b36a5715e3e4). Alle Werte sind erfunden. Die Rechenprobe prüft die Sollwerte separat. Die Integration in den Schutzlauf steht aus.

#2318 · Teil 1/2. Für generalprobe.rs bei Abruf und ABC einsetzbar. Nur synthetisch, 100000 ct Barbestand, Kauf 10 × 9600 ct. B separat als Altbestand einrichten. Jeden Schutzstand zweimal identisch liefern, ohne Ausführungs-IDs. H bezeichnet den höchsten bestätigten Schutzstand vor Abschluss. None in Spalte 5 bedeutet kein Folgeabruf. Bei T Vollfüllung ohne offene Order simulieren (false = kein Storno, den Offen-Zweig in abrufe dafür anpassen). B und Schutzphase brauchen ebenfalls den erweiterten Testaufbau. Jede Zeile frisch starten. Rust separat kompiliert und Rechenprobe für 18 Zeilen bestanden, kein Testurteil über den PR.


## Eigenständige Rechenprobe einschließlich Datensätzen

```rust
type Abruf<'a> = (&'a [(&'a str, u64, Option<i64>)], i64, u64, bool);
const ABC: (&str, u64, Option<i64>) = ("ABC", 4, Some(50));
// Soll = (Kaufstücke gebucht, Buchsaldo, Gebühren gebucht, Restlimit, offene Gebührenvorsorge)
type Soll = (u64,i64,i64,i64,i64);
const V:Soll=(0,100000,0,96000,218);
const A:Soll=(4,61550,50,57600,168);
const C:Soll=(4,61550,50,0,0);
const O:Soll=(6,42182,218,38400,0);
const S:Soll=(6,42182,218,0,0);
const Z:Soll=(6,42350,50,0,0);
const K:Soll=(6,42181,219,0,0);
const T:Soll=(10,3782,218,0,0);
const D:(&str,u64,Option<i64>)=("DEF",2,Some(168));
const ALT:Abruf<'static>=(&[ABC],61550,4,true);
const ENDE:Abruf<'static>=(&[ABC,D],42182,6,true);
// Nr, Start, B, bestätigte Schutzstände (Gesamtstücke, Broker-Cash), ggf. Folgeabruf, H danach, Soll
type Probe=(u8,Soll,u64,&'static [(u64,i64)],Option<Abruf<'static>>,u64,Soll);
const SECHS:&[(u64,i64)]=&[(6,42182)];
const PROBEN:&[Probe]=&[
 (1,A,0,SECHS,None,6,A),
 (2,A,0,SECHS,Some(ALT),6,A),
 (3,V,0,SECHS,Some(ALT),6,V),
 (4,A,0,SECHS,Some(ENDE),6,S),
 (4,A,0,SECHS,Some((&[D,ABC],42182,6,true)),6,S),
 (4,A,0,SECHS,Some((&[ABC,D],42182,6,false)),6,O),
 (5,A,0,SECHS,Some((&[ABC],42182,6,true)),6,A),
 (5,A,0,&[(6,42350)],Some((&[ABC,("DEF",2,None)],42350,6,true)),6,A),
 (5,A,0,&[(6,42350)],Some((&[ABC,("DEF",2,Some(0))],42350,6,true)),6,Z),
 (5,A,0,&[(6,42181)],Some((&[ABC,("DEF",2,Some(169))],42181,6,true)),6,K),
 (6,A,0,&[(4,61550),(6,42182),(6,42182),(8,22982),(6,42182)],Some(ENDE),8,A),
 (6,A,0,&[(8,22982)],Some((&[ABC,D,("GHI",4,Some(0))],3782,10,false)),8,T),
 (7,A,3,&[(9,42182)],Some((&[ABC],61550,7,true)),9,A),
 (7,A,3,&[(9,42182)],Some((&[ABC,D],42182,9,true)),9,S),
 (8,A,0,SECHS,None,6,A),
 (9,A,0,&[(4,61550),(6,42182)],Some(ALT),6,A),
 (10,A,0,SECHS,Some(ALT),6,A),
 (10,A,0,&[(4,61550)],Some(ALT),4,C),
];
fn main(){ for &(nr,vor,b,p,ab,h,soll) in PROBEN {
assert_eq!(p.iter().map(|x|x.0).max(),Some(h));
for (n,bar,g,l,r) in [vor,soll]{assert_eq!(bar,100000-9600*n as i64-g);if l>0{assert_eq!(l,96000-9600*n as i64);assert_eq!(r,218-g)}else{assert_eq!(r,0)}}
if vor!=soll {let (ids,bar,n,end)=ab.unwrap();assert_eq!(ids.iter().map(|i|i.1).sum::<u64>(),n-b);assert_eq!(soll.0,n-b);assert_eq!(bar,soll.1);assert_eq!(ids.iter().map(|i|i.2.unwrap()).sum::<i64>(),soll.2);assert!(n>=h);assert!(end||n==10||soll==O)}
assert!((1..=10).contains(&nr));}println!("{}",PROBEN.len());}
```

## Ablauf und Grenzen

Teil 2/2 · #2362 Soll, keine Abnahme. H aus #2318 gesondert ausweisen, falls außerhalb F1/F4. Beträge in ct. Restlimit und Gebührenvorsorge sind Prüfrechnung, keine zusätzlichen Abbuchungen. 3000 Puffer separat, echte_reserve() als Startüberschuss unverändert lassen. Offen oder Halt → Neukaufbudget 0.


1 A bleibt A. Gebunden 57600 + 168 = 57768, obwohl Broker 6 sieht. Keine DEF erfinden.

2 ALT zusätzlich als Verfall/Ablehnung prüfen. Unter H kein Abschluss, Klärungshalt und Meldung. Zweimal neu starten und ALT wiederholen. A bleibt A.

3 ABC als Beleg sichern, trotz gescheitertem Vergleich keine Buchung. V bindet 96218.

4 Beide ID-Folgen, Wiederholung, Neustart. O bindet noch 38400, erst ENDE → S. Nach 2 korrekte Nachlieferung verarbeiten, gesetzten Halt erhalten.

5 Fehlende Stückbelege oder DEF ohne Gebühr → offen A, vorhandene IDs sichern. None ist kein Some(0). Z gibt ungenutzte Vorsorge erst am Ende frei. K bucht 219 genau einmal, Überschreitung 1 → Kostenhalt.

6 H je Schritt 4/6/6/8/8. Rückgang sperrt, kein zweites Reservieren. T separat ohne vorigen Widerspruch. Zusatzprobe 11 Stück bei 3782 Cash > zulässige Stückzahl 10 → Klärung, A bleibt.

7 B=3 nur im Bestand, nicht erneut bezahlen. 7 sperrt, 9 passt. Andere Absicht, Konto oder Kontrakt erben H nicht.

8 Nach H=6 zusätzlich ein uneiniges Paar (6,42182)/(4,61550), Timeout oder fehlendes Feld einspeisen. Kein Abschluss, H bleibt 6. Identitätswiderspruch separat hart sperren.

9 Nach H=4 Schreiben von 6 vor/während/nach Persistenz abbrechen. Vor dauerhaftem Hinweis Prüfstart sichern oder Lücke melden. Unvollständig → nach Neustart gesperrt, kein erfundenes H. Nach Speicherung H=6. ALT unter Sperre nochmals gegen neuesten Stand prüfen, auch bei parallelem Schreiben zwischen Prüfung und Abschluss.

10 ALT nach Halt, manuellem Wiederanlauf und Tageswechsel sperren. Lesen aus → kein Abruf, H bleibt. Keine automatische Aufhebung. Kontrolle H=4 → C nur mit vollständigem Endbeleg.

F1 (#2233): Verbindungs-, Kurs- oder Orderfehler allein lösen keinen Dauerhalt aus. Wiederholung und Eskalation bei 3 Fehlern oder 15 min ändern A nicht. Bei fehlendem frischem Kurs nur frisch identifizierten eigenen Rest stornieren. Versand, Quittung und Kurserholung buchen nichts. Verlust-, Identitäts- und Buchungshalte bleiben.
F4 (#2292 P1–P6): Vorrang, Weckruf, 299/300-s-Warnschwelle, Haltstart binnen 60 s bei freiem Dienst und Neustart ändern keinen Cent. Unklarer Versand → sofort lesen, nie erneut senden. Journal unlesbar → sperren, keinen Nullstand erzeugen. Ohne Absicht 899/900 s unverändert. Neue Buchung nur mit eindeutigem Beleg und Abgleich, je ID einmal. Kein Freigeben durch Zeitablauf.
