//! Dieselbe IBKR-Bibliothek wie im Dienst, ausschließlich lokaler Testbroker.
use super::super::{ORDER, keine_weitere_nachricht};
use super::*;
use ibapi::subscriptions::SubscriptionItem;

#[derive(Clone, Copy, PartialEq, Eq)]
enum Echo {
    Keins,
    Vorher,
    Verspaetet,
}

fn probe(code: u8, id: u8, echo: Echo, abgleich: bool) -> io::Result<bool> {
    let listener = TcpListener::bind((Ipv4Addr::LOCALHOST, 0))?;
    let adresse = listener.local_addr()?;
    let netz = thread::spawn(move || {
        let mut strom = handschlag(&listener, KONTO)?;
        assert!(lese(&mut strom)?.starts_with(&nachricht_kopf()));
        let status = nachricht(
            IncomingMessages::OrderStatus as i32,
            b"\x08\x2a\x12\x09Submitted\x1a\x010\x22\x015\x30\xe7\x24\x48\xe5\x02",
        );
        if echo == Echo::Vorher {
            rahmen(&mut strom, &status)?;
        }
        rahmen(
            &mut strom,
            &nachricht(
                IncomingMessages::Error as i32,
                &[0x08, ORDER, 0x18, code, 0x01],
            ),
        )?;
        if echo == Echo::Verspaetet {
            assert!(lese(&mut strom)?.starts_with(&nachricht(
                OutgoingMessages::RequestManagedAccounts as i32,
                &[]
            )));
            // Erst während des erneuten Lesens kommt eine permId zur selben Order.
            rahmen(&mut strom, &status)?;
            verwaltete(&mut strom, KONTO)?;
        }
        keine_weitere_nachricht(&mut strom)
    });
    let client = testclient(adresse)?;
    assert_eq!(
        client.managed_accounts().map_err(io::Error::other)?,
        [KONTO]
    );
    let strom = client.order_update_stream().map_err(io::Error::other)?;
    let nr = client.next_order_id();
    assert_eq!(nr, i32::from(ORDER));
    let order = Order {
        account: KONTO.into(),
        order_ref: "test-201".into(),
        order_type: "LMT".into(),
        total_quantity: 5.0,
        limit_price: Some(1.0),
        ..Order::default()
    };
    let abo = client
        .place_order(nr, &Contract::stock("TEST").build(), &order)
        .map_err(io::Error::other)?;
    if echo == Echo::Vorher {
        assert!(matches!(
            abo.next_timeout(FRIST),
            Some(Ok(SubscriptionItem::Data(_)))
        ));
    }
    assert!(
        matches!(abo.next_timeout(FRIST), Some(Err(ibapi::Error::Notice(n))) if n.request_id == Some(nr) && n.code == i32::from(code))
    );
    let mut gelesen = false;
    let ergebnis = echtversand::pruefe_ablehnung(&client, i32::from(id), &strom, FRIST, || {
        gelesen = true;
        if echo == Echo::Verspaetet {
            let konten = client
                .managed_accounts()
                .map_err(|_| Brokerausfall::KeineAntwort)?;
            assert_eq!(konten, [KONTO]);
        }
        abgleich.then_some(()).ok_or(Brokerausfall::Unvollstaendig)
    });
    assert_eq!(gelesen, code == 0xc9 && id == ORDER && echo != Echo::Vorher);
    drop(abo);
    drop(strom);
    drop(client);
    netz.join().map_err(|_| io::Error::other("Testbroker"))??;
    Ok(ergebnis.is_ok())
}

#[test]
fn ablehnung_nur_fuer_genau_diese_order_ohne_echo_mit_gegenprobe() -> io::Result<()> {
    assert!(probe(0xc9, ORDER, Echo::Keins, true)?);
    assert!(!probe(0xc9, ORDER, Echo::Keins, false)?);
    assert!(!probe(0xc9, 43, Echo::Keins, true)?);
    assert!(!probe(0xc9, ORDER, Echo::Vorher, true)?);
    assert!(!probe(0xc9, ORDER, Echo::Verspaetet, true)?);
    assert!(!probe(0xcb, ORDER, Echo::Keins, true)?);
    Ok(())
}
