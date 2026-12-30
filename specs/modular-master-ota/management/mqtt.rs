use super::Runtime;
use crab_update::engine::State;
use crab_update::mqtt::{Receiver, MAX_PACKET};
use crab_update::mqtt_discovery::{Board, Responder, Topics, REQUEST_BYTES};
use esp_idf_svc::sys;
use std::ffi::{c_void, CString};
use std::collections::VecDeque;
use std::sync::atomic::{AtomicBool, AtomicU32, Ordering};
use std::sync::mpsc::{self, SyncSender};
use std::sync::Arc;
use std::time::Duration;

struct Message {
    generation: u32,
    topic: Option<String>,
    bytes: Vec<u8>,
    offset: usize,
    total: usize,
    retained: bool,
    qos: u8,
    data_channel: bool,
}
#[derive(Default)]
struct Connection {
    generation: AtomicU32,
    connected: AtomicBool,
}
struct Callback {
    control: SyncSender<Message>,
    data: SyncSender<Message>,
    connection: Arc<Connection>,
    data_topic: String,
    current_data: AtomicBool,
    discovery_topic: Option<String>,
    current_discovery: AtomicBool,
    discovery: SyncSender<Message>,
}

// The SDK task only copies bounded fragments. Flash and protocol work run on
// the worker, and queue overflow is recovered through application ACK retries.
extern "C" fn event_handler(arg: *mut c_void, _: sys::esp_event_base_t, _: i32, raw: *mut c_void) {
    if arg.is_null() || raw.is_null() {
        return;
    }
    unsafe {
        let ctx = &*(arg as *const Callback);
        let event = &*(raw as *const sys::esp_mqtt_event_t);
        match event.event_id {
            sys::esp_mqtt_event_id_t_MQTT_EVENT_CONNECTED => {
                ctx.connection.connected.store(true, Ordering::Release);
                ctx.connection.generation.fetch_add(1, Ordering::AcqRel);
            }
            sys::esp_mqtt_event_id_t_MQTT_EVENT_DISCONNECTED => {
                ctx.connection.connected.store(false, Ordering::Release);
                ctx.connection.generation.fetch_add(1, Ordering::AcqRel);
            }
            sys::esp_mqtt_event_id_t_MQTT_EVENT_DATA => {
                if event.data_len <= 0
                    || event.data_len > 4096
                    || event.total_data_len <= 0
                    || event.total_data_len as usize > MAX_PACKET
                    || event.current_data_offset < 0
                    || event.data.is_null()
                {
                    return;
                }
                let topic =
                    if event.topic_len > 0 && event.topic_len <= 128 && !event.topic.is_null() {
                        let bytes = std::slice::from_raw_parts(
                            event.topic as *const u8,
                            event.topic_len as usize,
                        );
                        match std::str::from_utf8(bytes) {
                            Ok(s) => Some(s.to_owned()),
                            Err(_) => return,
                        }
                    } else {
                        None
                    };
                if event.current_data_offset == 0 {
                    ctx.current_discovery.store(
                        topic.is_some() && topic.as_deref() == ctx.discovery_topic.as_deref(),
                        Ordering::Release,
                    );
                }
                if ctx.current_discovery.load(Ordering::Acquire) {
                    // Discovery cannot occupy either the control or data queue.
                    // It is a fixed-size single MQTT fragment, never retained.
                    if event.current_data_offset == 0 && event.data_len as usize == REQUEST_BYTES
                        && event.total_data_len as usize == REQUEST_BYTES && !event.retain && event.qos == 1
                    {
                        let bytes = std::slice::from_raw_parts(event.data as *const u8, REQUEST_BYTES).to_vec();
                        let _ = ctx.discovery.try_send(Message {
                            generation: ctx.connection.generation.load(Ordering::Acquire),
                            topic, bytes, offset: 0, total: REQUEST_BYTES, retained: false, qos: 1, data_channel: false,
                        });
                    }
                    return;
                }
                if event.current_data_offset == 0 {
                    ctx.current_data.store(
                        topic.as_deref() == Some(ctx.data_topic.as_str()),
                        Ordering::Release,
                    );
                }
                let bytes =
                    std::slice::from_raw_parts(event.data as *const u8, event.data_len as usize)
                        .to_vec();
                let msg = Message {
                    generation: ctx.connection.generation.load(Ordering::Acquire),
                    topic,
                    bytes,
                    offset: event.current_data_offset as usize,
                    total: event.total_data_len as usize,
                    retained: event.retain,
                    qos: event.qos as u8,
                    data_channel: ctx.current_data.load(Ordering::Acquire),
                };
                if msg.data_channel {
                    let _ = ctx.data.try_send(msg);
                } else {
                    let _ = ctx.control.try_send(msg);
                }
            }
            _ => {}
        }
    }
}

fn nonce(runtime: &Runtime) -> std::io::Result<[u8; 16]> {
    let mut value = [0u8; 16];
    super::rng::fill(runtime, &mut value)?;
    if value == [0; 16] { return Err(super::invalid()); }
    Ok(value)
}

pub fn spawn(runtime: &'static Runtime) -> std::io::Result<()> {
    let config = &runtime.config;
    if !config.mqtt_enabled {
        return Ok(());
    }
    if !config.mqtt_url.starts_with("mqtts://")
        || config.mqtt_ca.is_empty()
        || config.mqtt_cert.is_empty()
        || config.mqtt_key.is_empty()
        || config.mqtt_client_id.is_empty()
    {
        return Err(std::io::Error::new(
            std::io::ErrorKind::InvalidInput,
            "MQTT требует TLS и клиентский сертификат",
        ));
    }
    // Invalid provisioning is permanent until locally corrected. Do not retry it.
    let device_key = super::config::device_key(config).map_err(|_| {
        std::io::Error::new(std::io::ErrorKind::InvalidData, "MQTT: требуется отдельный ключ устройства")
    })?;
    std::thread::Builder::new()
        .name("crab-mqtt-supervisor".into())
        .stack_size(12288)
        .spawn(move || {
            for attempt in 1..=5 {
                match worker(runtime, &device_key) {
                    Ok(()) => return,
                    Err(_) => eprintln!("management MQTT: запуск не удался, попытка {attempt}/5"),
                }
                if attempt < 5 {
                    std::thread::sleep(Duration::from_secs(1 << (attempt - 1)));
                }
            }
            eprintln!("management MQTT: попытки исчерпаны, требуется локальное восстановление");
        })?;
    Ok(())
}

fn worker(runtime: &'static Runtime, device_key: &p256::ecdsa::SigningKey) -> std::io::Result<()> {
    let config = &runtime.config;
    let mut receiver = Receiver::new(&config.board_id, nonce(runtime)?)?;
    let url = CString::new(config.mqtt_url.as_str())?;
    let ca = CString::new(config.mqtt_ca.as_str())?;
    let cert = CString::new(config.mqtt_cert.as_str())?;
    let key = CString::new(config.mqtt_key.as_str())?;
    let client_id = CString::new(config.mqtt_client_id.as_str())?;
    let mut session = runtime.session()?;
    let discovery = if config.mqtt_discovery_scope.is_empty() { None } else {
        Some(Topics::new(&config.mqtt_discovery_scope)?)
    };
    let board = Board {
        id: config.board_id.clone(),
        name: if config.mqtt_discovery_name.is_empty() { config.board_id.clone() } else { config.mqtt_discovery_name.clone() },
        chip: runtime.inventory.chip.clone(),
        version: runtime.inventory.core_version.clone(),
        build_id: runtime.inventory.core_build_id.clone(),
        capabilities: if runtime.inventory.update_v1 { "ota".into() } else { String::new() },
    };
    let mut discovery_responder = Responder::default();
    let mut pending_discovery: Option<(u32, u64, Vec<u8>)> = None;
    {
            let (control_tx, control_rx) = mpsc::sync_channel(4);
            let (data_tx, data_rx) = mpsc::sync_channel(2);
            let (discovery_tx, discovery_rx) = mpsc::sync_channel(1);
            let connection = Arc::new(Connection::default());
            let callback = Box::new(Callback {
                control: control_tx,
                data: data_tx,
                connection: connection.clone(),
                data_topic: receiver.topics().data.clone(),
                current_data: AtomicBool::new(false),
                discovery_topic: discovery.as_ref().map(|t| t.request.clone()),
                current_discovery: AtomicBool::new(false),
                discovery: discovery_tx,
            });
            // Keep all strings and callback alive until the client is destroyed.
            unsafe {
                let mut conf = sys::esp_mqtt_client_config_t::default();
                conf.broker.address.uri = url.as_ptr();
                conf.broker.verification.certificate = ca.as_ptr();
                conf.broker.verification.certificate_len = ca.as_bytes_with_nul().len() as _;
                conf.broker.verification.skip_cert_common_name_check = false;
                conf.credentials.client_id = client_id.as_ptr();
                conf.credentials.authentication.certificate = cert.as_ptr();
                conf.credentials.authentication.certificate_len =
                    cert.as_bytes_with_nul().len() as _;
                conf.credentials.authentication.key = key.as_ptr();
                conf.credentials.authentication.key_len = key.as_bytes_with_nul().len() as _;
                conf.buffer.size = 1024;
                conf.buffer.out_size = 1024;
                conf.task.priority = 4;
                let client = sys::esp_mqtt_client_init(&conf);
                if client.is_null() {
                    return Err(super::invalid());
                }
                let arg = (&*callback as *const Callback as *mut Callback).cast::<c_void>();
                if sys::esp_mqtt_client_register_event(
                    client,
                    sys::esp_mqtt_event_id_t_MQTT_EVENT_ANY,
                    Some(event_handler),
                    arg,
                ) != 0
                    || sys::esp_mqtt_client_start(client) != 0
                {
                    sys::esp_mqtt_client_destroy(client);
                    return Err(super::invalid());
                }
                let mut generation = u32::MAX;
                let mut command: Option<(String, usize, Vec<u8>)> = None;
                let mut inventory_queue: VecDeque<Vec<u8>> = VecDeque::new();
                let mut last_status = 0;
                let mut terminal_since = None;
                let mut terminal_rotated = false;
                loop {
                    let now = runtime.now();
                    let g = connection.generation.load(Ordering::Acquire);
                    let connected = connection.connected.load(Ordering::Acquire);
                    if generation != g {
                        generation = g;
                        receiver.reset_fragments();
                        command = None;
                        inventory_queue.clear();
                        pending_discovery = None;
                        if connected {
                            let cmd = CString::new(receiver.topics().cmd.as_str()).unwrap();
                            let data = CString::new(receiver.topics().data.as_str()).unwrap();
                            sys::esp_mqtt_client_subscribe_single(client, cmd.as_ptr(), 1);
                            sys::esp_mqtt_client_subscribe_single(client, data.as_ptr(), 1);
                            if let Some(topics) = &discovery {
                                let topic = CString::new(topics.request.as_str()).unwrap();
                                sys::esp_mqtt_client_subscribe_single(client, topic.as_ptr(), 1);
                            }
                            last_status = 0;
                        }
                    }
                    let message = control_rx
                        .try_recv()
                        .ok()
                        .or_else(|| data_rx.try_recv().ok());
                    let mut response = None;
                    let mut inventory_response = None;
                    if let Some(m) = message {
                        if connected && m.generation == generation {
                            if !m.retained && m.qos == 1 && m.data_channel {
                                if let Ok(mut engine) = runtime.engine.lock() {
                                    response = receiver.fragment(&receiver.topics().data.clone(), &m.bytes,
                                        m.offset, m.total, false, 1, &mut engine, runtime.policy(),
                                        runtime.grant(session, true), now).ok().flatten();
                                }
                            } else if !m.retained && m.qos == 1 {
                                if m.offset == 0 {
                                    command = m.topic.filter(|t| t == &receiver.topics().cmd)
                                        .map(|t| (t, m.total, Vec::with_capacity(m.total)));
                                }
                                if let Some((_, total, bytes)) = command.as_mut() {
                                    if *total != m.total || bytes.len() != m.offset
                                        || m.bytes.len() > total.saturating_sub(bytes.len()) {
                                        command = None;
                                    } else {
                                        bytes.extend_from_slice(&m.bytes);
                                        if bytes.len() == *total {
                                            let (_, _, bytes) = command.take().unwrap();
                                            if crab_update::mqtt::is_inventory_request(&bytes) {
                                                inventory_response = receiver.inventory_response(&bytes,
                                                    runtime.grant(session, true), &runtime.inventory, device_key).ok();
                                            } else if let Ok(mut engine) = runtime.engine.lock() {
                                                response = receiver.fragment(&receiver.topics().cmd.clone(),
                                                    &bytes, 0, bytes.len(), false, 1, &mut engine,
                                                    runtime.policy(), runtime.grant(session, true), now).ok().flatten();
                                            }
                                        }
                                    }
                                }
                            }
                        }
                    } else {
                        // Only handle discovery when the OTA control/data queues
                        // were empty. One bounded pending reply, no scan work.
                        if connected {
                            if let Some(topics) = &discovery {
                                if let Ok(msg) = discovery_rx.try_recv() {
                                    if msg.generation == generation && pending_discovery.is_none() {
                                        if let Ok(Some(challenge)) = discovery_responder.accept(topics, &msg.bytes, now) {
                                            if let Ok(payload) = board.sign(topics, challenge, device_key) {
                                                // Stagger replies without a sleep or blocking queue.
                                                let mut jitter = [0u8;2];
                                                if super::rng::fill(runtime, &mut jitter).is_ok() {
                                                    pending_discovery = Some((generation, now + 50 + u16::from_le_bytes(jitter) as u64 % 350, payload));
                                                }
                                            }
                                        }
                                    }
                                }
                                if let Some((g, due, _)) = &pending_discovery {
                                    if *g == generation && now >= *due {
                                        let (_, _, payload) = pending_discovery.take().unwrap();
                                        if let Ok(topic) = topics.response(&board.id) { enqueue(client, &topic, &payload); }
                                    }
                                }
                            }
                        }
                        std::thread::sleep(Duration::from_millis(5));
                    }
                    if let Some(p) = response {
                        publish(client, p);
                    }
                    if let Some(chunks) = inventory_response {
                        inventory_queue = chunks.into();
                    }
                    if connected {
                        if let Some(payload) = inventory_queue.front() {
                            if enqueue(client, &receiver.topics().status, payload) {
                                inventory_queue.pop_front();
                            }
                        }
                    }
                    let state = if let Ok(mut engine) = runtime.engine.lock() {
                        let _ = engine.tick(now);
                        engine.state()
                    } else {
                        State::Faulted
                    };
                    if matches!(
                        state,
                        State::Aborted | State::RolledBack | State::Success | State::Faulted
                    ) {
                        let since = *terminal_since.get_or_insert(now);
                        // Keep the old session briefly for a lost final response.
                        if !terminal_rotated && now.saturating_sub(since) >= 30_000 {
                            if let (Ok(value), Ok(next)) = (nonce(runtime), runtime.session()) {
                                if receiver.rotate_nonce(value).is_ok() {
                                    session = next;
                                    terminal_rotated = true;
                                    last_status = 0;
                                }
                            }
                        }
                    } else {
                        terminal_since = None;
                        terminal_rotated = false;
                    }
                    if connected && (last_status == 0 || now.saturating_sub(last_status) >= 5000) {
                        let publication = runtime.engine.lock().ok().and_then(|engine| {
                            receiver
                                .snapshot(&engine, runtime.grant(session, true), &runtime.inventory)
                                .ok()
                        });
                        if let Some(p) = publication {
                            publish(client, p);
                        }
                        last_status = now;
                    }
                }
            }
    }
}

unsafe fn publish(client: sys::esp_mqtt_client_handle_t, p: crab_update::mqtt::Publication) {
    enqueue(client, &p.topic, &p.payload);
}

unsafe fn enqueue(client: sys::esp_mqtt_client_handle_t, topic: &str, payload: &[u8]) -> bool {
    // Limit disconnected/outstanding QoS1 data in the SDK outbox.
    if sys::esp_mqtt_client_get_outbox_size(client) > 16 * 1024 {
        return false;
    }
    if let Ok(topic) = CString::new(topic) {
        return sys::esp_mqtt_client_enqueue(
            client,
            topic.as_ptr(),
            payload.as_ptr().cast(),
            payload.len() as i32,
            1,
            0,
            true,
        ) >= 0;
    }
    false
}
