//! Flashing the prebuilt Rust master (`firmware/<chip>/` next to the program) from the editor and the CLI:
//! `espflash` as a library builds the ESP-IDF image from the master's ELF (its own second-stage
//! bootloader, the partition table of the image) and writes it over the USB serial port.

use std::path::{Path, PathBuf};

use espflash::connection::{Connection, ResetAfterOperation, ResetBeforeOperation};
use espflash::flasher::{FlashData, FlashFrequency, FlashMode, FlashSettings, Flasher};
use espflash::image_format::idf::IdfBootloaderFormat;
use espflash::image_format::ImageFormat;
use espflash::target::{Chip, ProgressCallbacks};
use serialport::{FlowControl, SerialPortType, UsbPortInfo};

/// Folder of the master images in a distribution (next to the program).
pub const FIRMWARE_DIR: &str = "firmware";
/// File names inside `firmware/<chip>/`.
pub const ELF_FILE: &str = "crab-master-rs.elf";
pub const PARTITIONS_FILE: &str = "partitions.csv";
pub const INFO_FILE: &str = "info.toml";

/// Chips the Rust master is built for.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum MasterChip {
    Esp32,
    Esp32c3,
    Esp32c6,
    Esp32s3,
}

impl MasterChip {
    /// The chip of a board by its FQBN (`esp32:esp32:<board>`); `None` for boards the Rust master
    /// does not run on (ESP32-S2/C2/C5/H2/P4, other cores).
    pub fn of_fqbn(fqbn: &str) -> Option<Self> {
        let mut parts = fqbn.split(':');
        let (vendor, arch, board) = (parts.next()?, parts.next()?, parts.next()?);
        if vendor != "esp32" || arch != "esp32" {
            return None;
        }
        let board = board.to_ascii_lowercase();
        if board.contains("c3") {
            Some(Self::Esp32c3)
        } else if board.contains("s3") {
            Some(Self::Esp32s3)
        } else if board.contains("c6") {
            Some(Self::Esp32c6)
        } else if ["s2", "c2", "c5", "h2", "p4"]
            .iter()
            .any(|chip| board.contains(&format!("esp32{chip}")))
        {
            None
        } else {
            Some(Self::Esp32)
        }
    }

    /// Folder name inside `firmware/`.
    pub fn dir_name(self) -> &'static str {
        match self {
            Self::Esp32 => "esp32",
            Self::Esp32c3 => "esp32c3",
            Self::Esp32s3 => "esp32s3",
            Self::Esp32c6 => "esp32c6",
        }
    }

    fn espflash(self) -> Chip {
        match self {
            Self::Esp32 => Chip::Esp32,
            Self::Esp32c3 => Chip::Esp32c3,
            Self::Esp32s3 => Chip::Esp32s3,
            Self::Esp32c6 => Chip::Esp32c6,
        }
    }
}

/// What `info.toml` of an image tells.
#[derive(Debug, Clone, Default, PartialEq, Eq, serde::Deserialize)]
pub struct ImageInfo {
    #[serde(default)]
    pub version: String,
    /// `MODCAPS` of the image, as the master reports it.
    #[serde(default)]
    pub modcaps: String,
}

/// A master image ready to be flashed.
#[derive(Debug, Clone)]
pub struct MasterImage {
    pub chip: MasterChip,
    pub elf: PathBuf,
    pub partitions: PathBuf,
    pub info: ImageInfo,
}

#[derive(Debug, thiserror::Error)]
pub enum FlashError {
    #[error("Rust-мастер не работает на плате {0}: нужна ESP32, ESP32-C3, ESP32-C6 или ESP32-S3")]
    UnsupportedBoard(String),
    #[error("нет образа мастера для {chip}: ожидался {path}")]
    MissingImage { chip: &'static str, path: PathBuf },
    #[error("не удалось прочитать {path}: {message}")]
    Read { path: PathBuf, message: String },
    #[error("порт {port}: {message}")]
    Port { port: String, message: String },
    #[error("прошивка: {0}")]
    Flash(String),
}

/// A `firmware` folder counts only if some chip folder in it holds a master image: a checkout
/// has `firmware/master-rs` (the sources) at the root, which must not hide `dist/`.
fn has_images(dir: &Path) -> bool {
    std::fs::read_dir(dir).is_ok_and(|rd| rd.flatten().any(|e| e.path().join(ELF_FILE).is_file()))
}

/// Where the master images are: `firmware/` next to the program, then up the folders (a checkout
/// runs from `target/<profile>`, the images are in `dist/CrabLogic/firmware`).
pub fn firmware_dir() -> Option<PathBuf> {
    let exe = std::env::current_exe().ok()?;
    exe.ancestors().skip(1).find_map(|dir| {
        [
            dir.join(FIRMWARE_DIR),
            dir.join("dist").join("CrabLogic").join(FIRMWARE_DIR),
        ]
        .into_iter()
        .find(|d| has_images(d))
    })
}

/// The image for a board in `firmware_dir`.
pub fn find_image(firmware_dir: &Path, fqbn: &str) -> Result<MasterImage, FlashError> {
    let chip =
        MasterChip::of_fqbn(fqbn).ok_or_else(|| FlashError::UnsupportedBoard(fqbn.to_owned()))?;
    let dir = firmware_dir.join(chip.dir_name());
    let elf = dir.join(ELF_FILE);
    let partitions = dir.join(PARTITIONS_FILE);
    for path in [&elf, &partitions] {
        if !path.is_file() {
            return Err(FlashError::MissingImage {
                chip: chip.dir_name(),
                path: path.clone(),
            });
        }
    }
    let info_path = dir.join(INFO_FILE);
    let info = match std::fs::read_to_string(&info_path) {
        Ok(text) => toml::from_str(&text).map_err(|e| FlashError::Read {
            path: info_path,
            message: e.to_string(),
        })?,
        Err(_) => ImageInfo::default(),
    };
    Ok(MasterImage {
        chip,
        elf,
        partitions,
        info,
    })
}

/// How the master on a board (its `id=` in `stats`) relates to the image of the program.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum MasterVerdict {
    /// A Rust master of the same version or newer.
    Current,
    /// A Rust master older than the image: (on the board, in the program).
    Older(String, String),
    /// Not the Rust master (the C++ one, or a master that does not tell its id).
    NotRust,
}

/// Start of the `id=` of the Rust master (`rs-<version>`).
pub const RUST_ID_PREFIX: &str = "rs-";

/// Compares `id=` of the master with the version of the image (`info.toml`); an image without a
/// version counts as current.
pub fn master_verdict(id: Option<&str>, image_version: Option<&str>) -> MasterVerdict {
    let Some(have) = id.and_then(|id| id.strip_prefix(RUST_ID_PREFIX)) else {
        return MasterVerdict::NotRust;
    };
    let numbers = |v: &str| -> Vec<u64> {
        v.split(|c: char| !c.is_ascii_digit())
            .filter(|p| !p.is_empty())
            .filter_map(|p| p.parse().ok())
            .collect()
    };
    match image_version.filter(|v| !numbers(v).is_empty()) {
        Some(want) if numbers(have) < numbers(want) => {
            MasterVerdict::Older(have.to_owned(), want.to_owned())
        }
        _ => MasterVerdict::Current,
    }
}

/// Version of the image for the board of `fqbn` in the distribution, if there is one.
pub fn image_version(fqbn: &str) -> Option<String> {
    let dir = firmware_dir()?;
    let image = find_image(&dir, fqbn).ok()?;
    Some(image.info.version).filter(|v| !v.is_empty())
}

/// USB serial ports of the computer (where boards show up), by name.
pub fn usb_ports() -> Vec<String> {
    let mut ports: Vec<String> = serialport::available_ports()
        .unwrap_or_default()
        .into_iter()
        .filter(|p| matches!(p.port_type, SerialPortType::UsbPort(_)))
        .map(|p| p.port_name)
        .collect();
    ports.sort();
    ports
}

/// The only USB serial port, or an error that lists what is there.
pub fn single_usb_port() -> Result<String, FlashError> {
    let ports = usb_ports();
    match ports.as_slice() {
        [one] => Ok(one.clone()),
        [] => Err(FlashError::Port {
            port: "USB".into(),
            message: "плата не найдена: подключите её по USB".into(),
        }),
        many => Err(FlashError::Port {
            port: many.join(", "),
            message: "найдено несколько портов, укажите нужный (--port)".into(),
        }),
    }
}

/// Exclusive C6 plaintext USB ROM session for an explicitly authorized OTA
/// layout migration. Never identifies or writes a board through network data.
#[cfg(windows)]
pub struct C6EnrollmentUsb {
    flasher: Flasher,
    pub mac: [u8; 6],
}
#[cfg(windows)]
impl C6EnrollmentUsb {
    pub fn connect(port: &str) -> Result<Self, FlashError> {
        use espflash::flasher::FlashSize;
        let error = |e: espflash::Error| FlashError::Flash(e.to_string());
        let usb = serialport::available_ports().ok().and_then(|ports| ports.into_iter().find(|p| p.port_name == port))
            .and_then(|p| match p.port_type { SerialPortType::UsbPort(i) => Some(i), _ => None })
            .ok_or_else(|| FlashError::Flash("Для подготовки OTA выберите физический USB-порт.".into()))?;
        let serial = serialport::new(port,115_200).flow_control(FlowControl::None).open_native()
            .map_err(|e| FlashError::Port {port:port.into(),message:e.to_string()})?;
        let connection = Connection::new(serial,usb,ResetAfterOperation::NoResetNoStub,
            ResetBeforeOperation::DefaultReset,115_200);
        let mut flasher=Flasher::connect(connection,true,true,false,Some(Chip::Esp32c6),Some(460_800)).map_err(error)?;
        let info=flasher.device_info().map_err(error)?;
        let security=flasher.security_info().map_err(error)?;
        if info.chip!=Chip::Esp32c6 || info.flash_size!=FlashSize::_4Mb
            || flasher.secure_download_mode() || security.flags & 7 != 0
            || security.flash_crypt_cnt.count_ones()%2 != 0 {
            let _=flasher.connection().reset();
            return Err(FlashError::Flash("Подготовка OTA поддерживает только C6 4 МБ без шифрования flash/secure boot.".into()));
        }
        let text=info.mac_address.ok_or_else(||FlashError::Flash("Нет аппаратного MAC.".into()))?;
        let mac=text.split(':').map(|x|u8::from_str_radix(x,16)).collect::<Result<Vec<_>,_>>()
            .ok().and_then(|v|v.try_into().ok()).ok_or_else(||FlashError::Flash("Некорректный MAC.".into()))?;
        Ok(Self{flasher,mac})
    }
    /// espflash validates the device-supplied MD5 over the complete raw read.
    /// Create a new exclusive file; fsync before any physical write.
    pub fn read_full(&mut self, path:&Path)->Result<Vec<u8>,FlashError> {
        let map=|e:std::io::Error| FlashError::Read{path:path.to_owned(),message:e.to_string()};
        std::fs::OpenOptions::new().create_new(true).write(true).open(path).map_err(map)?;
        self.flasher.read_flash(0,0x400000,4096,16,path.to_owned()).map_err(|e|FlashError::Flash(e.to_string()))?;
        let f=std::fs::OpenOptions::new().read(true).write(true).open(path).map_err(map)?;
        f.sync_all().map_err(map)?;
        let bytes=std::fs::read(path).map_err(map)?;
        if bytes.len()!=0x400000{return Err(FlashError::Flash("Неполный бэкап flash.".into()))}
        Ok(bytes)
    }
    /// Only known aligned ranges; the caller will verify the whole flash before reset.
    pub fn write_range(&mut self, offset:u32, bytes:&[u8], on_line:&mut dyn FnMut(&str), on_percent:&mut dyn FnMut(u8))->Result<(),FlashError>{
        if bytes.is_empty() || offset%4096!=0 || bytes.len()%4096!=0
            || offset as usize+bytes.len()>0x400000 {
            return Err(FlashError::Flash("Некорректный диапазон USB OTA.".into()));
        }
        let mut progress=Progress{on_line,addr:offset,total:1,shown:0,weights:vec![bytes.len()],
            index:0,completed:0,total_bytes:bytes.len(),on_percent};
        self.flasher.write_bin_to_flash(offset,bytes,&mut progress).map_err(|e|FlashError::Flash(e.to_string()))
    }
    pub fn reset(&mut self)->Result<(),FlashError>{
        self.flasher.connection().reset().map_err(|e|FlashError::Flash(e.to_string()))
    }
}

/// Progress of the writing, reported in whole tens of percent.
struct Progress<'a> {
    on_line: &'a mut dyn FnMut(&str),
    addr: u32,
    total: usize,
    shown: usize,
    weights: Vec<usize>,
    index: usize,
    completed: usize,
    total_bytes: usize,
    on_percent: &'a mut dyn FnMut(u8),
}

impl Progress<'_> {
    fn report(&mut self, current: usize) {
        let weight = self.weights.get(self.index).copied().unwrap_or(0);
        let bytes = self.completed + weight * current.min(self.total) / self.total.max(1);
        (self.on_percent)((bytes * 100 / self.total_bytes.max(1)).min(99) as u8);
    }
}

impl ProgressCallbacks for Progress<'_> {
    fn init(&mut self, addr: u32, total: usize) {
        self.addr = addr;
        self.total = total.max(1);
        self.shown = 0;
    }
    fn update(&mut self, current: usize) {
        self.report(current);
        let tenth = current * 10 / self.total;
        if tenth > self.shown {
            self.shown = tenth;
            (self.on_line)(&format!("0x{:06x}: {} %", self.addr, tenth * 10));
        }
    }
    fn verifying(&mut self) {}
    fn finish(&mut self, skipped: bool) {
        self.completed += self.weights.get(self.index).copied().unwrap_or(0);
        self.index += 1;
        self.report(0);
        if skipped {
            (self.on_line)(&format!("0x{:06x}: без изменений, пропущено", self.addr));
        }
    }
}

/// Flashes the image to the board on `port` and restarts it. Replaces the firmware of the board;
/// the modules in the `crabmod` partition stay (the master checks them at start).
pub fn flash_master(
    image: &MasterImage,
    port: &str,
    on_line: &mut dyn FnMut(&str),
) -> Result<(), FlashError> {
    flash_master_with_progress(image, port, on_line, &mut |_| {})
}

/// Reports aggregate, byte-weighted completion across all image segments.
pub fn flash_master_with_progress(
    image: &MasterImage,
    port: &str,
    on_line: &mut dyn FnMut(&str),
    on_percent: &mut dyn FnMut(u8),
) -> Result<(), FlashError> {
    let read = |path: &Path| {
        std::fs::read(path).map_err(|e| FlashError::Read {
            path: path.to_owned(),
            message: e.to_string(),
        })
    };
    let elf = read(&image.elf)?;
    let port_err = |message: String| FlashError::Port {
        port: port.to_owned(),
        message,
    };
    let usb = serialport::available_ports()
        .ok()
        .and_then(|ports| ports.into_iter().find(|p| p.port_name == port))
        .and_then(|p| match p.port_type {
            SerialPortType::UsbPort(info) => Some(info),
            _ => None,
        })
        .unwrap_or(UsbPortInfo {
            vid: 0,
            pid: 0,
            serial_number: None,
            manufacturer: None,
            product: None,
        });
    let serial = serialport::new(port, 115_200)
        .flow_control(FlowControl::None)
        .open_native()
        .map_err(|e| port_err(e.to_string()))?;
    let connection = Connection::new(
        serial,
        usb,
        ResetAfterOperation::HardReset,
        ResetBeforeOperation::DefaultReset,
        115_200,
    );
    on_line(&format!("Подключение к {port}..."));
    let flash_err = |e: espflash::Error| FlashError::Flash(e.to_string());
    let mut flasher = Flasher::connect(
        connection,
        true,
        true,
        false, // explicit flash must rewrite even if identical
        Some(image.chip.espflash()),
        Some(460_800),
    )
    .map_err(flash_err)?;
    let chip = flasher.chip();
    // Protect the enrolled transient layout even if the application has
    // crashed and cannot report its capability. This is a physical table
    // recognition check, not an update authorization.
    if chip == Chip::Esp32c6 {
        let table = flasher.checksum_md5(0x8000, 3072).map_err(flash_err)?;
        if table == 0x721daf4ae81917f3b7557e77b9445dffu128 {
            let _ = flasher.connection().reset();
            return Err(FlashError::Flash("Обнаружена OTA-разметка C6. Обычная прошивка запрещена: используйте защищённое обновление.".into()));
        }
    }
    let xtal = chip
        .xtal_frequency(flasher.connection())
        .map_err(flash_err)?;
    let size = flasher.flash_detect().ok().flatten();
    // Both masters are built for 80 MHz flash; the image header must say so, or the bootloader
    // keeps the slow default of 40 MHz (the C3 then stepped ~1.5x slower, bench of 13.11.2026).
    let freq = Some(FlashFrequency::_80Mhz);
    // QIO, as both masters are built (`sdkconfig.defaults*`): code and AOT modules are read
    // through the cache over 4 lines; on the ESP32 bench of 13.11.2026 that made steps 30–60 %
    // shorter than DIO.
    let flash_data = FlashData::new(
        FlashSettings::new(Some(FlashMode::Qio), size, freq),
        0,
        None,
        chip,
        xtal,
    );
    let format =
        IdfBootloaderFormat::new(&elf, &flash_data, Some(&image.partitions), None, None, None)
            .map_err(flash_err)?;
    on_line(&format!(
        "Запись мастера {} ({})...",
        image.chip.dir_name(),
        if image.info.version.is_empty() {
            "версия не указана"
        } else {
            image.info.version.as_str()
        }
    ));
    let weights: Vec<_> = format
        .clone()
        .flash_segments()
        .map(|s| s.data.len())
        .collect();
    let total_bytes = weights.iter().sum();
    on_percent(0);
    let mut progress = Progress {
        weights,
        total_bytes,
        index: 0,
        completed: 0,
        on_percent,
        on_line,
        addr: 0,
        total: 1,
        shown: 0,
    };
    flasher
        .load_image_to_flash(&mut progress, ImageFormat::EspIdf(format))
        .map_err(flash_err)?;
    flasher
        .connection()
        .reset_after(true, chip)
        .map_err(flash_err)?;
    (progress.on_percent)(100);
    (progress.on_line)("Мастер записан, плата перезапущена");
    Ok(())
}

#[cfg(test)]
mod tests {
    #[test]
    fn aggregate_progress_is_monotonic_with_skipped_segments() {
        let mut events = Vec::new();
        {
            let mut on_line = |_: &str| {};
            let mut on_percent = |n| events.push(n);
            let mut p = Progress {
                on_line: &mut on_line,
                addr: 0,
                total: 1,
                shown: 0,
                weights: vec![10, 20, 70],
                index: 0,
                completed: 0,
                total_bytes: 100,
                on_percent: &mut on_percent,
            };
            p.finish(true); // espflash can skip a segment without init
            p.init(0x8000, 2);
            p.update(1);
            p.update(2);
            p.finish(false);
            p.init(0x10000, 7);
            p.update(3);
            p.update(7);
            p.finish(false);
        }
        assert_eq!(events, [10, 20, 30, 30, 60, 99, 99]);
    }

    use super::*;

    #[test]
    fn chip_follows_the_board() {
        assert_eq!(
            MasterChip::of_fqbn("esp32:esp32:esp32"),
            Some(MasterChip::Esp32)
        );
        assert_eq!(
            MasterChip::of_fqbn("esp32:esp32:esp32da"),
            Some(MasterChip::Esp32)
        );
        assert_eq!(
            MasterChip::of_fqbn("esp32:esp32:esp32c3"),
            Some(MasterChip::Esp32c3)
        );
        assert_eq!(
            MasterChip::of_fqbn("esp32:esp32:lolin_c3_mini"),
            Some(MasterChip::Esp32c3)
        );
        assert_eq!(
            MasterChip::of_fqbn("esp32:esp32:esp32s3"),
            Some(MasterChip::Esp32s3)
        );
        assert_eq!(
            MasterChip::of_fqbn("esp32:esp32:esp32c6"),
            Some(MasterChip::Esp32c6)
        );
        assert_eq!(MasterChip::of_fqbn("esp32:esp32:esp32s2"), None);
        assert_eq!(MasterChip::of_fqbn("avr:avr:uno"), None);
    }

    #[test]
    fn master_on_the_board_is_compared_with_the_image() {
        assert_eq!(master_verdict(None, Some("2.0.0")), MasterVerdict::NotRust);
        assert_eq!(
            master_verdict(Some("0123456789abcdef"), Some("2.0.0")),
            MasterVerdict::NotRust
        );
        assert_eq!(
            master_verdict(Some("rs-0.1.0"), Some("2.0.0")),
            MasterVerdict::Older("0.1.0".into(), "2.0.0".into())
        );
        assert_eq!(
            master_verdict(Some("rs-2.0.0"), Some("2.0.0")),
            MasterVerdict::Current
        );
        assert_eq!(
            master_verdict(Some("rs-2.0.10"), Some("2.0.9")),
            MasterVerdict::Current
        );
        assert_eq!(
            master_verdict(Some("rs-0.1.0"), None),
            MasterVerdict::Current
        );
    }

    #[test]
    fn image_is_found_by_chip() {
        let root = std::env::temp_dir().join(format!("crab_flash_{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&root);
        let dir = root.join("esp32c3");
        std::fs::create_dir_all(&dir).unwrap();
        assert!(matches!(
            find_image(&root, "esp32:esp32:esp32c3"),
            Err(FlashError::MissingImage { .. })
        ));
        std::fs::write(dir.join(ELF_FILE), b"elf").unwrap();
        std::fs::write(dir.join(PARTITIONS_FILE), b"csv").unwrap();
        std::fs::write(
            dir.join(INFO_FILE),
            "version = \"2.0.0\"\nmodcaps = \"flashmod,abi5\"\n",
        )
        .unwrap();
        let image = find_image(&root, "esp32:esp32:esp32c3").unwrap();
        assert_eq!(image.chip, MasterChip::Esp32c3);
        assert_eq!(image.info.version, "2.0.0");
        assert!(matches!(
            find_image(&root, "esp32:esp32:esp32"),
            Err(FlashError::MissingImage { chip: "esp32", .. })
        ));
        assert!(matches!(
            find_image(&root, "esp32:esp32:esp32s3"),
            Err(FlashError::MissingImage {
                chip: "esp32s3",
                ..
            })
        ));
        assert!(matches!(
            find_image(&root, "esp32:esp32:esp32s2"),
            Err(FlashError::UnsupportedBoard(_))
        ));
        let _ = std::fs::remove_dir_all(&root);
    }
}
