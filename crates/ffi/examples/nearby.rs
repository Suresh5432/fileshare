//! An app in the server's nearby rooms, for `apps/web-link/test/nearby.test.mjs`: it takes
//! every file it is offered, and sends one to each browser that comes with its code.
//!
//!   nearby <server> <folder> <code> [file to send]

use sharely_ffi::{NearbyFileStatus, NearbyVisibility, SharelyClient};
use std::collections::HashSet;

fn main() {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let [server, folder, code, rest @ ..] = args.as_slice() else {
        panic!("nearby <server> <folder> <code> [file to send]");
    };
    let client = SharelyClient::new(format!("{folder}/app.sqlite")).unwrap();
    client.connect_server(server.clone()).unwrap();
    let rooms = client
        .open_nearby(
            NearbyVisibility::Contacts,
            Some(code.clone()),
            format!("{folder}/received"),
        )
        .unwrap();
    let (mut version, mut sent, mut told) = (0, HashSet::new(), HashSet::new());
    loop {
        let now = rooms.next_state(version, 5000);
        version = now.version;
        for offer in &now.offers {
            rooms.accept(offer.id.clone());
        }
        if let [file, ..] = rest {
            for peer in &now.peers {
                if sent.insert(peer.id.clone()) {
                    rooms.send(peer.id.clone(), file.clone()).unwrap();
                }
            }
        }
        for file in now.files {
            let ended = !matches!(
                file.status,
                NearbyFileStatus::Waiting | NearbyFileStatus::Moving
            );
            if ended && told.insert(file.id.clone()) {
                let way = if file.sent { "sent" } else { "received" };
                println!("{way} {:?} {} {:?}", file.status, file.path, file.error);
            }
        }
    }
}
