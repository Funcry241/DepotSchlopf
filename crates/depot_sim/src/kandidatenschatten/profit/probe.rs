//! P10. Vorab bestimmter einziger Kandidat. Termine unabhängig vom Ergebnis wählen.
use super::*;

#[derive(Default)]
pub(super) struct Probe {
    naechster: Option<Datum>,
    daten: Vec<Option<(i64, i64, i64)>>,
}
impl Probe {
    pub fn faellig(&self, datum: Datum) -> bool {
        self.daten.len() < 16
            && self.naechster.is_none_or(|abstand| datum >= abstand)
            && Datum::neu(2026, 12, 28).is_some_and(|abstand| datum >= abstand)
    }
    pub fn merke(&mut self, ende: Datum, werte: Option<&Ergebnisse>) {
        let vergleich = werte.and_then(|werte| {
            let kandidat = werte.get("Gemeinsam")?;
            let ergebnis = werte.get("EUNL")?;
            let reihe = werte.get("Stärke")?;
            // Zweite Gebührenlast als Kostenstress. Keine Hochrechnung auf ein Jahr.
            Some((
                kandidat.netto.checked_sub(kandidat.gebuehr)?,
                kandidat.netto.checked_sub(ergebnis.netto)?,
                kandidat.netto.checked_sub(reihe.netto)?,
            ))
        });
        self.daten.push(vergleich);
        self.naechster = ende.plus_tage(if self.daten.len() == 8 { 46 } else { 1 });
    }
    fn gruppe(daten: &[Option<(i64, i64, i64)>]) -> bool {
        let summe = daten
            .iter()
            .try_fold((0_i64, 0_i64, 0_i64), |(netto, etf, regel), wert| {
                let (n, e, r) = (*wert)?;
                Some((
                    netto.checked_add(n)?,
                    etf.checked_add(e)?,
                    regel.checked_add(r)?,
                ))
            });
        daten.len() == 8 && summe.is_some_and(|(n, e, r)| n > 0 && e > 0 && r > 0)
    }
    pub fn bericht(&self, text: &mut String) {
        let luecken = self.daten.iter().filter(|x| x.is_none()).count();
        let positiv = Self::gruppe(self.daten.get(..8).unwrap_or_default())
            && Self::gruppe(self.daten.get(8..).unwrap_or_default());
        let urteil = if luecken > 0 {
            "Datenlücke · kein Hinweis"
        } else if positiv {
            "Papierkandidat zur unabhängigen Nachprüfung"
        } else if self.daten.len() < 16 {
            "offen"
        } else {
            "Bedingungen verfehlt"
        };
        let _ = writeln!(
            text,
            "\n### P10 · Feste Papierprobe 1\n\nGesamtes Journal ab 28.12.2026 und V3. Gemeinsam mit 10.000 EUR gegen EUNL und Stärke. Je acht überlappungsfreie 20T-Fenster, dazwischen 45 Kalendertage Abstand. Jede Gruppe muss im Mittel beide Vergleiche schlagen und mit doppelten Ordergebühren positiv bleiben. {} von 16 Terminen, {luecken} offen. **{urteil}**. Nur Vorprüfung, kein Signifikanznachweis. Das V3-Haupturteil bleibt getrennt. Keine Handelsfreigabe.\n",
            self.daten.len()
        );
        for (index, wert) in self.daten.iter().enumerate() {
            let nr = index.saturating_add(1);
            if let Some((stress, etf, regel)) = wert {
                let _ = writeln!(
                    text,
                    "- Fenster {nr} · Kostenstress {stress:+} · gegen EUNL {etf:+} · gegen Stärke {regel:+} Cent"
                );
            } else {
                let _ = writeln!(text, "- Fenster {nr} · offen");
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn luecke_und_nachteil_sperren() {
        assert!(Probe::gruppe(&[Some((1, 1, 1)); 8]));
        assert!(!Probe::gruppe(&[Some((1, 1, 0)); 8]));
        assert!(!Probe::gruppe(&[None; 8]));
        assert!(!Probe::gruppe(&[Some((1, 1, 1)); 7]));
    }

    #[test]
    fn sperrfrist_auch_bei_luecken() -> Result<(), String> {
        let tag = Datum::neu(2027, 1, 7).ok_or("Tag")?;
        let mut probe = Probe::default();
        assert!(probe.faellig(tag));
        for _ in 0..8 {
            probe.merke(tag, None);
        }
        assert!(!probe.faellig(tag.plus_tage(45).ok_or("Abstand")?));
        assert!(probe.faellig(tag.plus_tage(46).ok_or("Abstand")?));
        let mut text = String::new();
        probe.bericht(&mut text);
        assert!(text.contains("Datenlücke"));
        Ok(())
    }
}
