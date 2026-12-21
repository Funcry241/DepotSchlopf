# Quellenprobe im Papierbetrieb

Der Aufruf `depot_dienst --quellenschatten` liest bis zu 4 MB normalisierte, bereits zulässig bezogene Daten von der Standardeingabe. Er gibt ausschließlich Summen aus. Weder Abruf noch Übergabe an KI, Auftrag oder Journal sind aktiviert. Für alle folgenden Anbieter bleibt die Erlaubnis für regelmäßige maschinelle Abrufe zu prüfen. Die Links belegen Veröffentlichungsorte.

Pro Zeile stehen durch Tabulator getrennt Art, Datum (JJJJ-MM-TT), genau eine bestätigte ISIN aus den zehn deutschen Aktien und die Kennung. Bei Adhoc und Eigengeschaeft ist das die stabile Dokumentkennung unabhängig von der URL. Bei Position folgen auf den normalisierten Inhaber die Basispunkte der Netto-Leerverkaufsposition am Positionsdatum. Bei GDELT folgt auf die Artikelkennung der Ton in Tausendsteln. Nur vollständige Datensätze vergleichen. Eine fehlende Meldung bedeutet keine Nullposition. Widersprüche unter demselben Schlüssel unterbrechen die Änderungskette. Fehlerzeilen beginnen mit 429 oder Ausfall und einem Tabulator.

## Q1 · Veröffentlichungsorte

- [SAP](https://www.sap.com/investors/de/financial-news/ad-hoc-news.html)
- [Siemens](https://www.siemens.com/de-de/company/investor-relations/ad-hoc-releases/)
- [Allianz](https://www.allianz.com/de/investor_relations/mitteilungen/insiderinformationen.html)
- [Deutsche Telekom](https://www.telekom.com/de/investor-relations/finanzpublikationen/ad-hoc-mitteilungen)
- [BASF](https://www.basf.com/global/de/investors/basf-at-a-glance/corporate-governance/directors-dealings)
- [Mercedes-Benz](https://group.mercedes-benz.com/investoren/berichte-news/ad-hoc/)
- [Münchener Rück](https://www.munichre.com/de/unternehmen/investoren/pflichtveroeffentlichungen/ad-hoc-meldungen.newsalert.html)
- [Deutsche Börse](https://www.deutsche-boerse.com/dbg-de/investor-relations/mitteilungen-und-services/ad-hoc-meldungen)
- [Infineon](https://www.infineon.com/de/about/investor/news)
- [BMW](https://www.bmwgroup.com/de/investor-relations/adhoc-kapitalmarktmeldungen.html)

## Q3 und Q2

Der [Bundesanzeiger](https://www.bundesanzeiger.de/pub/de/nlp) bietet einen CSV-Download. Vor der Übernahme müssen die Spalten und die Bedingungen für die Weiterverwendung bestätigt werden. Keine sitzungsabhängigen Adressen fest einbauen.

[GDELT](https://gdeltproject.org/data.html) bleibt eine Forschungsquelle. Die Probe ermittelt Artikelanzahl und mittleren Ton nur aus den gelieferten Einzelbelegen. Trefferlisten mit gekürzter Ausgabe belegen kein vollständiges Tagesvolumen. Vor einem regelmäßigen Abruf die [Abrufbegrenzung](https://blog.gdeltproject.org/ukraine-api-rate-limiting-web-ngrams-3-0/) und Abdeckung prüfen.
