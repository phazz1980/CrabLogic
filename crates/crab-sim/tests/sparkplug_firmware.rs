//! Hosts the actual master Sparkplug implementation without an ESP32 or broker.
extern crate self as esp_idf_svc;

pub mod mqtt {
    pub fn note(_: String) {}
    pub fn touch() {}
    pub mod client {
        #[derive(Clone, Copy)]
        pub enum QoS {
            AtMostOnce,
        }
        #[derive(Default)]
        pub struct EspMqttClient<'a> {
            pub subscriptions: Vec<String>,
            pub packets: Vec<(String, Vec<u8>)>,
            _lifetime: std::marker::PhantomData<&'a ()>,
        }
        impl EspMqttClient<'_> {
            pub fn subscribe(&mut self, topic: &str, _: QoS) -> Result<i32, ()> {
                self.subscriptions.push(topic.to_owned());
                Ok(1)
            }
            pub fn enqueue(
                &mut self,
                topic: &str,
                _: QoS,
                _: bool,
                bytes: &[u8],
            ) -> Result<i32, ()> {
                self.packets.push((topic.to_owned(), bytes.to_vec()));
                Ok(1)
            }
        }
    }
}

mod devices {
    pub static TIME: std::sync::atomic::AtomicU32 = std::sync::atomic::AtomicU32::new(0);
    pub fn uptime_ms() -> u64 {
        TIME.load(std::sync::atomic::Ordering::Relaxed).into()
    }
}
mod spin {
    use std::sync::{Mutex, MutexGuard};
    pub struct Spin<T>(Mutex<T>);
    impl<T> Spin<T> {
        pub const fn new(t: T) -> Self {
            Self(Mutex::new(t))
        }
        pub fn lock_ceiling(&self) -> MutexGuard<'_, T> {
            self.0.lock().unwrap()
        }
        pub fn lock_scan(&self) -> MutexGuard<'_, T> {
            self.0.lock().unwrap()
        }
    }
}
mod net {
    pub fn unix_ms() -> Option<u64> {
        None
    }
}
#[allow(dead_code)]
#[path = "../../../firmware/master-rs/src/board/sparkplug.rs"]
mod sparkplug;

#[test]
fn master_publishes_utf8_string_birth_and_changed_data() {
    use self::{
        devices::TIME,
        sparkplug::{call, Session},
    };
    use crate::mqtt::client::EspMqttClient;
    use crab_kernel::host::Mem;
    use std::sync::atomic::Ordering::Relaxed;

    let mut bytes = vec![0; 256];
    bytes[..14].copy_from_slice(b"PlantNodeModeT");
    let mut owner = 0;
    let mut op = |op, a, b, c| call(&mut owner, op, a, b, c, &mut Mem::new(Some(&mut bytes)));
    assert_eq!(op(30, 62, 0, 0), 0);
    op(30, 1, 0, 5);
    op(30, 2, 5, 4);
    op(30, 63, 0, 0);
    op(30, 4, 1, 0);
    let slot = op(31, 9, 4, 3);
    let numeric = op(31, 13, 1, 1);
    let command_slot = op(36, 9, 5, 1);
    assert_eq!(slot, 0);
    assert_eq!(numeric, 1);
    assert_eq!(command_slot, 2);
    op(32, numeric, 42, 0);
    assert_eq!(op(35, numeric, 0, 0), -1);
    assert_eq!(op(35, slot, 0, -1), -1);
    assert_eq!(op(35, slot, 255, 2), -1);
    let auto = "Авто".as_bytes();
    bytes[16..16 + auto.len()].copy_from_slice(auto);
    let mut mem = Mem::new(Some(&mut bytes));
    assert_eq!(
        call(&mut owner, 35, slot, 16, auto.len() as i32, &mut mem),
        0
    );
    let mut client = EspMqttClient::default();
    let mut session = Session::new();
    TIME.store(600, Relaxed);
    session.poll(&mut client, true);
    assert_eq!(client.packets.len(), 1);
    assert_eq!(client.subscriptions, ["spBv1.0/Plant/NCMD/Node"]);
    assert_eq!(&client.packets[0].0, "spBv1.0/Plant/NBIRTH/Node");
    let mut encoded = vec![0x20, 12, 0x7a, auto.len() as u8];
    encoded.extend_from_slice(auto);
    assert!(client.packets[0]
        .1
        .windows(encoded.len())
        .any(|w| w == encoded));
    assert!(client.packets[0]
        .1
        .windows(4)
        .any(|w| w == [0x20, 3, 0x50, 42]));
    TIME.store(900, Relaxed);
    assert_eq!(
        call(&mut owner, 35, slot, 16, auto.len() as i32, &mut mem),
        0
    );
    session.poll(&mut client, true);
    assert_eq!(client.packets.len(), 1, "unchanged String does not publish");

    assert_eq!(call(&mut owner, 35, slot, 0, 0, &mut mem), 0);
    session.poll(&mut client, true);
    assert_eq!(client.packets[1].0, "spBv1.0/Plant/NDATA/Node");
    assert!(client.packets[1]
        .1
        .windows(6)
        .any(|w| w == [0x10, 1, 0x20, 12, 0x7a, 0]));
    TIME.store(1200, Relaxed);
    assert_eq!(
        call(&mut owner, 35, slot, 16, auto.len() as i32, &mut mem),
        0
    );
    session.poll(&mut client, true);
    assert_eq!(client.packets.len(), 3);
    assert!(client.packets[2]
        .1
        .windows(encoded.len())
        .any(|w| w == encoded));

    use crab_sparkplug::{Metric, Payload, Value};
    let command = |timestamp, alias, value| {
        Payload {
            timestamp: Some(timestamp),
            metrics: vec![Metric::alias(alias, value)],
            seq: None,
        }
        .encode()
    };
    let good = command(10, 3, Value::Int32(-17));
    let take = |owner: &mut u32, mem: &mut Mem<'_>| call(owner, 37, command_slot, 32, 4, mem);
    assert_eq!(take(&mut owner, &mut mem), -1);
    for wrong in [
        b"spBv1.0/Another/NCMD/Node".as_slice(),
        b"spBv1.0/Plant/DCMD/Node",
        b"spBv1.0/Plant/NCMD/Node/device",
    ] {
        sparkplug::on_command(wrong, &good);
        assert_eq!(take(&mut owner, &mut mem), -1);
    }
    let exact = b"spBv1.0/Plant/NCMD/Node";
    sparkplug::on_command(exact, &command(9, 3, Value::Bool(true)));
    sparkplug::on_command(exact, &command(9, 1, Value::Text("no".into())));
    assert_eq!(take(&mut owner, &mut mem), -1);
    sparkplug::on_command(exact, &good);
    assert_eq!(take(&mut owner, &mut mem), 4);
    assert_eq!(mem.slice(32, 4).unwrap(), &(-17i32).to_le_bytes());
    sparkplug::on_command(exact, &good);
    assert_eq!(take(&mut owner, &mut mem), -1);
    sparkplug::on_command(exact, &command(11, 3, Value::Int32(3)));
    session.track(true);
    assert!(session.track(false));
    assert_eq!(take(&mut owner, &mut mem), -1);
    TIME.store(1500, Relaxed);
    session.poll(&mut client, true);
    assert_eq!(client.subscriptions.len(), 2);
    sparkplug::on_command(exact, &command(11, 3, Value::Int32(3)));
    assert_eq!(take(&mut owner, &mut mem), -1);
    sparkplug::on_command(exact, &command(12, 3, Value::Int32(4)));
    let mut other = 0;
    assert_eq!(take(&mut other, &mut mem), -1);
    assert_eq!(take(&mut owner, &mut mem), 4);
    sparkplug::release(&mut owner);
    assert_eq!(owner, 0);
}
