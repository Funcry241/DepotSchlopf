//! Reguläre Mitglieder am Einstiegstag. Grenzen links einschließlich, rechts
//! ausschließlich. Getrennte Intervalle auch bei Rückkehr und Gattungswechsel.
//! Quellen und Reichweite siehe docs/daxhistorie.md.
use super::{Datum, Isin};

pub(super) struct Abschnitt {
    pub id: Isin,
    pub name: &'static str,
    pub von: Datum,
    pub bis: Option<Datum>,
    pub folge: &'static str,
}

impl Abschnitt {
    pub fn aktiv(&self, tag: Datum) -> bool {
        self.von <= tag && self.bis.is_none_or(|ab| tag < ab)
    }
}

pub(super) fn laden() -> Option<Vec<Abschnitt>> {
    DATEN
        .lines()
        .map(|zeile| {
            let mut felder = zeile.split('|');
            let id = Isin::neu(felder.next()?).ok()?;
            let name = felder.next()?;
            let von = Datum::lies(felder.next()?)?;
            let bis = match felder.next()? {
                "" => None,
                s => Some(Datum::lies(s)?),
            };
            let folge = felder.next()?;
            if felder.next().is_some()
                || bis.is_some_and(|ab| ab <= von)
                || name.is_empty()
                || folge.is_empty() != bis.is_none()
            {
                return None;
            }
            Some(Abschnitt {
                id,
                name,
                von,
                bis,
                folge,
            })
        })
        .collect()
}

// ISIN | Name | ab | ab wann nicht mehr Mitglied | Prüfbedarf ab Wechsel
const DATEN: &str = "DE000A1EWWW0|Adidas|2015-01-01||
DE0008404005|Allianz|2015-01-01||
DE000BASF111|BASF|2015-01-01||
DE000BAY0017|Bayer|2015-01-01||
DE0005200000|Beiersdorf|2015-01-01|2021-03-22|Weiterkurs
DE0005190003|BMW Stamm|2015-01-01||
DE000CBK1001|Commerzbank|2015-01-01|2018-09-24|Weiterkurs
DE0005439004|Continental|2015-01-01||
DE0007100000|Daimler / Mercedes-Benz|2015-01-01||
DE0005140008|Deutsche Bank|2015-01-01||
DE0005810055|Deutsche Börse|2015-01-01|2016-07-18|Umtauschstatus
DE0005552004|Deutsche Post / DHL|2015-01-01||
DE0005557508|Deutsche Telekom|2015-01-01||
DE000ENAG999|E.ON|2015-01-01||
DE0005785604|Fresenius|2015-01-01|2026-08-13|ISIN-Wechsel
DE000FRE5EN2|Fresenius|2026-08-13||
DE0005785802|Fresenius Medical Care|2015-01-01|2023-03-20|Weiterkurs
DE0006047004|Heidelberg Materials|2015-01-01||
DE0006048432|Henkel Vorzug|2015-01-01||
DE0006231004|Infineon|2015-01-01||
DE000KSAG888|K+S|2015-01-01|2016-03-21|Weiterkurs
DE0005470405|Lanxess|2015-01-01|2015-09-21|Weiterkurs
DE0006483001|Linde AG|2015-01-01|2017-10-25|Umtauschstatus
DE0008232125|Lufthansa|2015-01-01|2020-06-22|Weiterkurs
DE0006599905|Merck|2015-01-01||
DE0008430026|Münchener Rück|2015-01-01||
DE0007037129|RWE Stamm|2015-01-01||
DE0007164600|SAP|2015-01-01||
DE0007236101|Siemens|2015-01-01||
DE0007500001|Thyssenkrupp|2015-01-01|2019-09-23|Weiterkurs
DE0007664039|Volkswagen Vorzug|2015-01-01||
DE000A1ML7J1|Vonovia|2015-09-21||
DE000PSM7770|ProSiebenSat.1|2016-03-21|2018-03-19|Weiterkurs
DE000A2AA253|Deutsche Börse eingereicht|2016-07-18|2017-04-04|Rücktausch
DE0005810055|Deutsche Börse|2017-04-04||
DE000A2E4L75|Linde eingereicht|2017-10-25|2018-10-29|Umtausch in plc
DE0006062144|Covestro|2018-03-19|2024-12-27|Übernahme
DE0007472060|Wirecard|2018-09-24|2020-08-24|Insolvenz und Handelsende
IE00BZ12WP82|Linde plc|2018-10-29|2023-02-27|Delisting und Umtausch
DE000A0D9PT0|MTU|2019-09-23||
DE000A0HN5C6|Deutsche Wohnen|2020-06-22|2021-10-29|Übernahme
DE000A2E4K43|Delivery Hero|2020-08-24|2022-06-20|Weiterkurs
DE000ENER6Y0|Siemens Energy|2021-03-22|2022-03-21|Weiterkurs
NL0000235190|Airbus|2021-09-20||
DE000A1DAHH0|Brenntag|2021-09-20||
DE000A161408|HelloFresh|2021-09-20|2022-09-19|Weiterkurs
DE000PAH0038|Porsche Holding Vorzug|2021-09-20|2026-06-22|Weiterkurs
DE0006969603|Puma|2021-09-20|2022-12-19|Weiterkurs
NL0012169213|Qiagen|2021-09-20|2024-01-30|Kapitalrückzahlung und Zusammenlegung
DE0007165631|Sartorius Vorzug|2021-09-20|2025-09-22|Weiterkurs
DE000SHL1006|Siemens Healthineers|2021-09-20||
DE000SYM9999|Symrise|2021-09-20||
DE000ZAL1111|Zalando|2021-09-20||
DE0005200000|Beiersdorf|2021-10-29|2022-03-21|Weiterkurs
DE000DTR0CK8|Daimler Truck|2022-03-21||
DE0008402215|Hannover Rück|2022-03-21||
DE0005200000|Beiersdorf|2022-06-20||
DE000ENER6Y0|Siemens Energy|2022-09-19||
DE000PAG9113|Porsche AG Vorzug|2022-12-19|2025-09-22|Weiterkurs
DE000CBK1001|Commerzbank|2023-02-27||
DE0007030009|Rheinmetall|2023-03-20||
NL0015001WM6|Qiagen|2024-01-30|2025-01-29|Kapitalrückzahlung und Zusammenlegung
NL0015002CX3|Qiagen|2025-01-29|2026-01-08|Kapitalrückzahlung und Zusammenlegung
DE0005785802|Fresenius Medical Care|2024-12-27||
DE0006602006|GEA Group|2025-09-22||
DE000A12DM80|Scout24|2025-09-22||
NL0015002SN0|Qiagen|2026-01-08||
DE0006070006|Hochtief|2026-06-22||";
