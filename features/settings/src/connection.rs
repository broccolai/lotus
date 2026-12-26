use std::io::{self, BufReader};

use iced::futures::channel::mpsc;
use iced::futures::{SinkExt, executor};
use lotus_settings_protocol::{self as preview, Reply, Request};

pub fn send(request: &Request) -> io::Result<()> {
    preview::write(&mut io::stdout().lock(), request)
}

pub fn acknowledge_open() -> io::Result<()> {
    if std::env::var_os("LOTUS_SETTINGS_HANDSHAKE").is_some() {
        send(&Request::Opened(env!("CARGO_PKG_VERSION").to_owned()))?;
    }
    Ok(())
}

pub fn replies() -> mpsc::Receiver<Option<Reply>> {
    let (mut sender, receiver) = mpsc::channel(8);
    std::thread::spawn(move || {
        let stdin = io::stdin();
        let mut reader = BufReader::new(stdin.lock());
        loop {
            let message = preview::read(&mut reader).ok().flatten();
            let closed = message.is_none();
            if executor::block_on(sender.send(message)).is_err() || closed {
                break;
            }
        }
    });
    receiver
}
