//! Die lesende Ordersicht ist dieselbe wie beim Papier-Wiederanlauf.

use depot_journal::bereich::{Bereich, Papier};
use depot_journal::ibkr_auftrag::{Brokerausfall, Brokerorder, Pilotabfrage, StornoKennung};
use depot_kern::Isin;
use depot_sammler::ibkr::pilotstand::lies_auftrag;
use depot_sammler::ibkr::pilotstand::lies_auftrag_im_wiederanlauf;
use ibapi::Client;
use ibapi::client::blocking::NoticeStream;

pub(super) fn order(
    client: &Client,
    hinweise: &NoticeStream,
    papier: &Bereich<Papier>,
    abfrage: &Pilotabfrage,
    isin: &Isin,
    api_order_id: Option<i32>,
    eigener_storno: bool,
) -> Result<Brokerorder, Brokerausfall> {
    lies_auftrag(
        client,
        hinweise,
        papier,
        abfrage,
        isin,
        api_order_id,
        eigener_storno,
    )
    .map_err(|_| abrufausfall(client))
}

pub(super) fn wiederanlauf(
    client: &Client,
    hinweise: &NoticeStream,
    papier: &Bereich<Papier>,
    abfrage: &Pilotabfrage,
    isin: &Isin,
    kennung: Option<&StornoKennung>,
) -> Result<Brokerorder, Brokerausfall> {
    lies_auftrag_im_wiederanlauf(client, hinweise, papier, abfrage, isin, kennung)
        .map_err(|_| abrufausfall(client))
}

fn abrufausfall(client: &Client) -> Brokerausfall {
    if client.is_connected() {
        Brokerausfall::Unvollstaendig
    } else {
        Brokerausfall::KeineAntwort
    }
}
