//! Papiersitzung mit lokalem synthetischem Broker und gepinntem IBKR-Transport.

use std::io::{self, Read, Write};
use std::net::{Ipv4Addr, SocketAddr, TcpListener, TcpStream};
use std::path::PathBuf;
use std::sync::atomic::{AtomicU32, Ordering};
use std::thread;
use std::time::Duration;

use depot_kern::ibkr_papier::KONTO_DATEI;
use ibapi::{IncomingMessages, OutgoingMessages};

use super::{Brokerausfall, CLIENT_ID, Client, OrderStatusKind, StornoKennung, Versand};
use depot_journal::bereich::{Bereich, Papier};

const FRIST: Duration = Duration::from_secs(5);
const KONTO: &str = "DU12345";
const ORDER: u8 = 42;
const PROTO_KENNER: i32 = 200;

struct Testdaten(PathBuf);

impl Testdaten {
    fn neu() -> io::Result<Self> {
        static NR: AtomicU32 = AtomicU32::new(0);
        let id = NR.fetch_add(1, Ordering::Relaxed);
        let pfad = std::env::temp_dir().join(format!(
            "depot-auftrag-papier-test-{}-{id}",
            std::process::id()
        ));
        std::fs::create_dir(&pfad)?;
        Ok(Self(pfad))
    }

    fn sitzung(&self, adresse: SocketAddr) -> io::Result<Versand> {
        std::fs::write(self.0.join(KONTO_DATEI), KONTO)?;
        let papier = Bereich::<Papier>::laden(&self.0).map_err(io::Error::other)?;
        let client = Client::builder()
            .address(adresse.to_string())
            .client_id(CLIENT_ID)
            .max_reconnect_attempts(0)
            .connect()
            .map_err(io::Error::other)?;
        Versand::aus_client(papier, client).map_err(fehler)
    }
}

impl Drop for Testdaten {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

fn fehler(fehler: Brokerausfall) -> io::Error {
    io::Error::other(format!("{fehler:?}"))
}

fn rahmen(strom: &mut TcpStream, inhalt: &[u8]) -> io::Result<()> {
    let laenge = u32::try_from(inhalt.len()).map_err(io::Error::other)?;
    strom.write_all(&laenge.to_be_bytes())?;
    strom.write_all(inhalt)
}

fn lese(strom: &mut TcpStream) -> io::Result<Vec<u8>> {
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
    let mut nachricht = kopf.saturating_add(PROTO_KENNER).to_be_bytes().to_vec();
    nachricht.extend_from_slice(felder);
    nachricht
}

fn verwaltete(strom: &mut TcpStream, konto: &str) -> io::Result<()> {
    let laenge = u8::try_from(konto.len()).map_err(io::Error::other)?;
    let mut felder = vec![0x0a, laenge];
    felder.extend_from_slice(konto.as_bytes());
    rahmen(
        strom,
        &nachricht(IncomingMessages::ManagedAccounts as i32, &felder),
    )
}

fn handschlag(listener: &TcpListener, aktuelle_konten: &str) -> io::Result<TcpStream> {
    let (mut strom, _) = listener.accept()?;
    strom.set_read_timeout(Some(FRIST))?;
    strom.set_write_timeout(Some(FRIST))?;
    let mut kennung = [0; 4];
    strom.read_exact(&mut kennung)?;
    assert_eq!(&kennung, b"API\0");
    assert!(lese(&mut strom)?.starts_with(b"v"));
    rahmen(&mut strom, b"213\x0020261208 09:30:00 UTC\x00")?;
    assert!(lese(&mut strom)?.starts_with(&nachricht(OutgoingMessages::StartApi as i32, &[])));
    rahmen(
        &mut strom,
        &nachricht(IncomingMessages::NextValidId as i32, &[0x08, ORDER]),
    )?;
    verwaltete(&mut strom, KONTO)?;
    assert!(lese(&mut strom)?.starts_with(&nachricht(
        OutgoingMessages::RequestManagedAccounts as i32,
        &[]
    )));
    verwaltete(&mut strom, aktuelle_konten)?;
    Ok(strom)
}

fn keine_weitere_nachricht(strom: &mut TcpStream) -> io::Result<()> {
    let mut nachricht = [0];
    match strom.read(&mut nachricht)? {
        0 => Ok(()),
        _ => Err(io::Error::other("Unerwartete weitere Broker-Nachricht")),
    }
}

#[test]
fn echtkonto_nach_handschlag_verriegelt_den_papierport_vor_dem_schreibaufruf() -> io::Result<()> {
    let daten = Testdaten::neu()?;
    let listener = TcpListener::bind((Ipv4Addr::LOCALHOST, 0))?;
    let adresse = listener.local_addr()?;
    let broker =
        thread::spawn(move || keine_weitere_nachricht(&mut handschlag(&listener, "U12345")?));

    let sitzung = daten.sitzung(adresse)?;
    assert_eq!(sitzung.pruefe_konto(), Err(Brokerausfall::Unvollstaendig));
    let nothalt =
        depot_journal::bereichshalt::ist_kontoverwechslung(&daten.0).map_err(io::Error::other)?;
    assert!(nothalt);
    drop(sitzung);
    broker
        .join()
        .map_err(|_| io::Error::other("Testbroker fehlgeschlagen"))?
}

#[test]
fn liest_bestaetigten_einzelstorno_aus_realem_loopback_transport() -> io::Result<()> {
    let daten = Testdaten::neu()?;
    let listener = TcpListener::bind((Ipv4Addr::LOCALHOST, 0))?;
    let adresse = listener.local_addr()?;
    let broker = thread::spawn(move || {
        let mut strom = handschlag(&listener, KONTO)?;
        assert!(lese(&mut strom)?.starts_with(&nachricht(
            OutgoingMessages::CancelOrder as i32,
            &[0x08, ORDER]
        )));
        // Protobuf Error 202 zur API-Order-ID, danach der dazu passende Endstatus.
        rahmen(
            &mut strom,
            &nachricht(
                IncomingMessages::Error as i32,
                &[0x08, ORDER, 0x18, 0xca, 0x01],
            ),
        )?;
        let status = b"\x08\x2a\x12\x09Cancelled\x1a\x010\x22\x015\x30\xe7\x24\x48\xe5\x02";
        rahmen(
            &mut strom,
            &nachricht(IncomingMessages::OrderStatus as i32, status),
        )?;
        keine_weitere_nachricht(&mut strom)
    });

    let sitzung = daten.sitzung(adresse)?;
    sitzung.pruefe_konto().map_err(fehler)?;
    let api_order_id = sitzung.client.next_order_id();
    assert_eq!(api_order_id, i32::from(ORDER));
    let kennung = StornoKennung {
        konto: KONTO.into(),
        referenz: "c1-0123456789abcdef01234567".into(),
        broker_id: 4_711,
        api_order_id,
        client_id: CLIENT_ID,
    };
    let abo = sitzung
        .client
        .cancel_order(api_order_id, "")
        .map_err(io::Error::other)?;
    let beleg = sitzung.storno_lesen(&abo, &kennung, 5).map_err(fehler)?;
    assert_eq!(beleg.kennung, kennung);
    assert_eq!(beleg.zustand, OrderStatusKind::Cancelled);
    assert_eq!(beleg.ausgefuehrt, 0);
    drop(abo);
    drop(sitzung);
    broker
        .join()
        .map_err(|_| io::Error::other("Testbroker fehlgeschlagen"))?
}
