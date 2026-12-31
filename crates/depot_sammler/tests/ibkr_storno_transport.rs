//! C2-Gegenprobe mit ibapi und einem isolierten TCP-Testbroker. Der Client bekommt ausschließlich
//! die von diesem Test geöffnete Loopback-Adresse. Der Testbroker meldet eine erfundene
//! Handshake-Identität und bricht unmittelbar nach dem synthetischen Storno ab.

use std::io::{self, Read, Write};
use std::net::{Shutdown, SocketAddr, TcpListener, TcpStream};
use std::sync::mpsc::{self, RecvTimeoutError};
use std::thread;
use std::time::{Duration, Instant};

use ibapi::{Client, Error, IncomingMessages, OutgoingMessages};

mod ibkr_storno_journal;

const FRIST: Duration = Duration::from_secs(5);
const JOURNALFRIST: Duration = Duration::from_secs(30);
const SCHRITT: Duration = Duration::from_millis(5);
const CLIENT: i32 = 356;
const ORDER: u8 = 41;
const PROTO_OFFSET: i32 = 200;
const KONTO: &str = "DU12345";

fn rahmen_schreiben(strom: &mut TcpStream, inhalt: &[u8]) -> io::Result<()> {
    let laenge = u32::try_from(inhalt.len()).map_err(io::Error::other)?;
    strom.write_all(&laenge.to_be_bytes())?;
    strom.write_all(inhalt)
}

fn rahmen_lesen(strom: &mut TcpStream) -> io::Result<Vec<u8>> {
    let mut laenge = [0; 4];
    strom.read_exact(&mut laenge)?;
    let laenge = usize::try_from(u32::from_be_bytes(laenge)).map_err(io::Error::other)?;
    if !(1..=4_096).contains(&laenge) {
        return Err(io::Error::other("Ungültige Testbroker-Rahmenlänge"));
    }
    let mut inhalt = vec![0; laenge];
    strom.read_exact(&mut inhalt)?;
    Ok(inhalt)
}

fn nachricht(kopf: i32, felder: &[u8]) -> Vec<u8> {
    let mut rahmen = kopf.saturating_add(PROTO_OFFSET).to_be_bytes().to_vec();
    rahmen.extend_from_slice(felder);
    rahmen
}

fn konten_melden(strom: &mut TcpStream) -> io::Result<()> {
    let mut konto = b"\x0a\x07".to_vec();
    konto.extend_from_slice(KONTO.as_bytes());
    rahmen_schreiben(
        strom,
        &nachricht(IncomingMessages::ManagedAccounts as i32, &konto),
    )
}

fn handschlag(strom: &mut TcpStream) -> io::Result<()> {
    let mut kennung = [0; 4];
    strom.read_exact(&mut kennung)?;
    assert_eq!(&kennung, b"API\0");
    let version = rahmen_lesen(strom)?;
    assert!(version.starts_with(b"v"));
    rahmen_schreiben(strom, b"213\x0020261116 09:30:00 UTC\x00")?;
    let start = rahmen_lesen(strom)?;
    assert!(start.starts_with(&nachricht(OutgoingMessages::StartApi as i32, &[])));
    rahmen_schreiben(
        strom,
        &nachricht(IncomingMessages::NextValidId as i32, &[0x08, ORDER]),
    )?;
    konten_melden(strom)
}

fn verbinde_testbroker(adresse: SocketAddr) -> Result<Client, String> {
    Client::builder()
        .address(adresse.to_string())
        .client_id(CLIENT)
        .max_reconnect_attempts(0)
        .connect()
        .map_err(|fehler| fehler.to_string())
}

fn storno_an_fake(adresse: SocketAddr) -> Result<(), String> {
    let client = verbinde_testbroker(adresse)?;
    let order = client.next_order_id();
    if order != i32::from(ORDER) {
        return Err(format!(
            "Falsche synthetische Order-ID beim Handshake: {order}"
        ));
    }
    storno_mit_abbruch(&client, order)
}

fn storno_mit_abbruch(client: &Client, order: i32) -> Result<(), String> {
    let storno = client
        .cancel_order(order, "")
        .map_err(|fehler| fehler.to_string())?;
    let antwort = storno.next_timeout(FRIST);
    if !matches!(antwort, Some(Err(Error::ConnectionReset))) {
        return Err(format!(
            "Storno-Abo muss ohne Antwort abbrechen: {antwort:?}"
        ));
    }
    let verbindung = client.wait_connected();
    if !matches!(verbindung, Err(Error::ConnectionFailed)) || client.is_connected() {
        return Err(format!(
            "Die Transportsitzung muss beendet bleiben: {verbindung:?}"
        ));
    }
    if let Some(antwort) = storno.try_next() {
        return Err(format!("Das beendete Storno-Abo meldet noch: {antwort:?}"));
    }
    Ok(())
}

fn annehmen(listener: &TcpListener) -> io::Result<Option<TcpStream>> {
    match listener.accept() {
        Ok((strom, _)) => Ok(Some(strom)),
        Err(fehler) if fehler.kind() == io::ErrorKind::WouldBlock => Ok(None),
        Err(fehler) => Err(fehler),
    }
}

#[test]
fn verbindungsabbruch_nach_einzelnem_storno_beendet_abo_ohne_neue_verbindung() -> io::Result<()> {
    pruefe_stornoabbruch(0, |adresse, _| storno_an_fake(adresse))
}

fn pruefe_stornoabbruch(
    kontoabrufe: usize,
    arbeite: impl FnOnce(SocketAddr, mpsc::Sender<()>) -> Result<(), String> + Send + 'static,
) -> io::Result<()> {
    let listener = TcpListener::bind("127.0.0.1:0")?;
    listener.set_nonblocking(true)?;
    let adresse = listener.local_addr()?;
    let (sender, empfang) = mpsc::sync_channel(1);
    let (beginn_abruf, abrufe) = mpsc::channel();
    let client = thread::spawn(move || sender.send(arbeite(adresse, beginn_abruf)));

    let beginn = Instant::now();
    let mut strom = loop {
        if let Some(strom) = annehmen(&listener)? {
            break strom;
        }
        if beginn.elapsed() >= FRIST {
            return Err(io::Error::other(
                "Der Testclient hat keine Verbindung aufgebaut",
            ));
        }
        thread::sleep(SCHRITT);
    };
    strom.set_nonblocking(false)?;
    strom.set_read_timeout(Some(FRIST))?;
    strom.set_write_timeout(Some(FRIST))?;
    handschlag(&mut strom)?;
    for _ in 0..kontoabrufe {
        // Zwischen den Abrufen prüft das Journal u. a. den Abdruck der laufenden Datei.
        // Die TCP-Lesefrist gilt ab Abrufbeginn, nicht schon während dieser lokalen Arbeit.
        abrufe.recv_timeout(JOURNALFRIST).map_err(|fehler| {
            io::Error::other(format!("Kontoabruf nach Journalprüfung fehlt: {fehler}"))
        })?;
        let abruf = rahmen_lesen(&mut strom)?;
        assert!(abruf.starts_with(&nachricht(
            OutgoingMessages::RequestManagedAccounts as i32,
            &[],
        )));
        konten_melden(&mut strom)?;
    }
    let storno = rahmen_lesen(&mut strom)?;
    assert!(storno.starts_with(&nachricht(
        OutgoingMessages::CancelOrder as i32,
        &[0x08, ORDER]
    )));
    strom.shutdown(Shutdown::Both)?;
    drop(strom);

    // Listener bis zum terminalen Client-Ergebnis offen halten. Auch ein Reconnect, der
    // noch vor dem Handshake hängen bleibt, muss auf der Gegenseite als TCP-Verbindung auffallen.
    let beginn = Instant::now();
    loop {
        assert!(
            annehmen(&listener)?.is_none(),
            "Der Client hat sich erneut verbunden"
        );
        match empfang.recv_timeout(SCHRITT) {
            Ok(ergebnis) => {
                ergebnis.map_err(io::Error::other)?;
                break;
            }
            Err(RecvTimeoutError::Timeout) if beginn.elapsed() < FRIST => {}
            Err(fehler) => return Err(io::Error::other(fehler)),
        }
    }
    client
        .join()
        .map_err(|_| io::Error::other("Client-Testthread abgebrochen"))?
        .map_err(|_| io::Error::other("Kein Ergebnis aus dem Client-Testthread"))?;
    assert!(
        annehmen(&listener)?.is_none(),
        "Der Client hat sich erneut verbunden"
    );
    Ok(())
}
