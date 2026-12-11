use std::io;
use crate::hid::{HidDevice, HidDeviceInfo, enumerate_hid};

pub const ELGATO_VID: u16 = 0x0FD9;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ImageFormat {
    Jpeg,
    Bmp,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ImageTransform {
    None,
    Rotate180,
    Rotate90Cw,
}

#[derive(Debug, Clone, Copy)]
pub struct UnitInfo {
    pub rows: usize,
    pub cols: usize,
    pub key_width: u32,
    pub key_height: u32,
    pub lcd_width: u32,
    pub lcd_height: u32,
}

#[allow(dead_code)]
#[derive(Debug, Clone, Copy)]
pub struct DeviceSpec {
    pub pid: u16,
    pub name: &'static str,
    pub model_code: &'static str,
    pub cols: usize,
    pub rows: usize,
    pub key_width: u32,
    pub key_height: u32,
    pub image_format: ImageFormat,
    pub transform: ImageTransform,
    pub is_v2_protocol: bool,
    pub key_state_offset: usize,
}

impl DeviceSpec {
    pub fn key_count(&self) -> usize {
        self.cols * self.rows
    }

    pub fn from_pid(pid: u16) -> Option<Self> {
        match pid {
            // Stream Deck MK.2 (Scissor Keys - 20GBL9901)
            0x00A5 => Some(Self {
                pid,
                name: "Stream Deck MK.2 (Scissor Keys)",
                model_code: "20GBL9901",
                cols: 5,
                rows: 3,
                key_width: 72,
                key_height: 72,
                image_format: ImageFormat::Jpeg,
                transform: ImageTransform::Rotate180,
                is_v2_protocol: true,
                key_state_offset: 4,
            }),
            // Stream Deck MK.2 (Standard & v2)
            0x0080 | 0x00B9 => Some(Self {
                pid,
                name: "Stream Deck MK.2",
                model_code: "20GBA9901",
                cols: 5,
                rows: 3,
                key_width: 72,
                key_height: 72,
                image_format: ImageFormat::Jpeg,
                transform: ImageTransform::Rotate180,
                is_v2_protocol: true,
                key_state_offset: 4,
            }),
            // Stream Deck Original Rev 2
            0x006D => Some(Self {
                pid,
                name: "Stream Deck (Rev 2)",
                model_code: "20GAA9902",
                cols: 5,
                rows: 3,
                key_width: 72,
                key_height: 72,
                image_format: ImageFormat::Jpeg,
                transform: ImageTransform::Rotate180,
                is_v2_protocol: true,
                key_state_offset: 4,
            }),
            // Stream Deck XL (v1 & v2)
            0x006C | 0x008F => Some(Self {
                pid,
                name: "Stream Deck XL",
                model_code: "20GAT9901",
                cols: 8,
                rows: 4,
                key_width: 96,
                key_height: 96,
                image_format: ImageFormat::Jpeg,
                transform: ImageTransform::Rotate180,
                is_v2_protocol: true,
                key_state_offset: 4,
            }),
            // Stream Deck +
            0x0084 => Some(Self {
                pid,
                name: "Stream Deck +",
                model_code: "20GBD9901",
                cols: 4,
                rows: 2,
                key_width: 120,
                key_height: 120,
                image_format: ImageFormat::Jpeg,
                transform: ImageTransform::None,
                is_v2_protocol: true,
                key_state_offset: 4,
            }),
            // Stream Deck Neo
            0x009A => Some(Self {
                pid,
                name: "Stream Deck Neo",
                model_code: "20GBJ9901",
                cols: 4,
                rows: 2,
                key_width: 96,
                key_height: 96,
                image_format: ImageFormat::Jpeg,
                transform: ImageTransform::Rotate180,
                is_v2_protocol: true,
                key_state_offset: 4,
            }),
            // Stream Deck Mini (v1 / v2 / MK.2)
            0x0063 | 0x0090 | 0x00B3 => Some(Self {
                pid,
                name: "Stream Deck Mini",
                model_code: "20GAI9901",
                cols: 3,
                rows: 2,
                key_width: 80,
                key_height: 80,
                image_format: ImageFormat::Bmp,
                transform: ImageTransform::Rotate90Cw,
                is_v2_protocol: false,
                key_state_offset: 1,
            }),
            _ => None,
        }
    }
}

pub struct StreamDeck {
    hid: HidDevice,
    pub spec: DeviceSpec,
    last_keys: Vec<bool>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum DeckEvent {
    KeyDown(usize),
    KeyUp(usize),
}

impl StreamDeck {
    pub fn find_all() -> io::Result<Vec<(HidDeviceInfo, DeviceSpec)>> {
        let devs = enumerate_hid(Some(ELGATO_VID))?;
        let mut out = Vec::new();
        for d in devs {
            if let Some(spec) = DeviceSpec::from_pid(d.product_id) {
                out.push((d, spec));
            }
        }
        Ok(out)
    }

    pub fn open_first() -> io::Result<Self> {
        let found = Self::find_all()?;
        let (info, mut spec) = found.into_iter().next().ok_or_else(|| {
            io::Error::new(
                io::ErrorKind::NotFound,
                "No supported Elgato Stream Deck found on USB HID",
            )
        })?;
        let hid = HidDevice::open(info)?;
        let mut deck = Self {
            hid,
            spec,
            last_keys: vec![false; spec.key_count()],
        };
        // Dynamically verify hardware geometry from Feature Report 0x08 when supported
        if spec.is_v2_protocol {
            if let Ok(unit) = deck.get_unit_info() {
                if unit.rows > 0 && unit.cols > 0 && unit.key_width > 0 && unit.key_height > 0 {
                    spec.rows = unit.rows;
                    spec.cols = unit.cols;
                    spec.key_width = unit.key_width;
                    spec.key_height = unit.key_height;
                    deck.spec = spec;
                    deck.last_keys = vec![false; spec.key_count()];
                }
            }
        }
        Ok(deck)
    }

    pub fn info(&self) -> &HidDeviceInfo {
        &self.hid.info
    }

    pub fn raw_feature_report(&self, id: u8) -> io::Result<Vec<u8>> {
        self.hid.get_feature_report(id)
    }

    /// Reads LD (bootloader) firmware version via Feature Report 0x04
    pub fn get_bootloader_version(&self) -> io::Result<String> {
        let data = self.hid.get_feature_report(0x04)?;
        if data.len() <= 6 {
            return Ok(String::new());
        }
        Ok(extract_ascii(&data[6..]))
    }

    /// Reads AP2 (primary application) firmware version via Feature Report 0x05
    pub fn get_firmware_version(&self) -> io::Result<String> {
        let data = self.hid.get_feature_report(0x05)?;
        let start = if self.spec.is_v2_protocol { 6 } else { 5 };
        if data.len() <= start {
            return Ok(String::new());
        }
        Ok(extract_ascii(&data[start..]))
    }

    /// Reads hardware serial number via Feature Report 0x06
    pub fn get_serial_number(&self) -> io::Result<String> {
        let data = self.hid.get_feature_report(0x06)?;
        if data.len() <= 2 {
            return Ok(String::new());
        }
        let len = data[1] as usize;
        if len > 0 && 2 + len <= data.len() {
            Ok(extract_ascii(&data[2..2 + len]))
        } else {
            Ok(extract_ascii(&data[2..]))
        }
    }

    /// Parses Feature Report 0x08 (Unit Information):
    ///   [0]=0x08, [1]=rows, [2]=cols, [3..5]=key_w LE, [5..7]=key_h LE,
    ///   [7..9]=lcd_w LE, [9..11]=lcd_h LE
    pub fn get_unit_info(&self) -> io::Result<UnitInfo> {
        let data = self.hid.get_feature_report(0x08)?;
        if data.len() < 11 || data[0] != 0x08 {
            return Err(io::Error::new(
                io::ErrorKind::InvalidData,
                "Unexpected UnitInfo report format",
            ));
        }
        Ok(UnitInfo {
            rows: data[1] as usize,
            cols: data[2] as usize,
            key_width: u16::from_le_bytes([data[3], data[4]]) as u32,
            key_height: u16::from_le_bytes([data[5], data[6]]) as u32,
            lcd_width: u16::from_le_bytes([data[7], data[8]]) as u32,
            lcd_height: u16::from_le_bytes([data[9], data[10]]) as u32,
        })
    }

    /// Reads idle sleep timeout (seconds) via Feature Report 0x0A
    pub fn get_sleep_timeout_secs(&self) -> io::Result<u32> {
        let data = self.hid.get_feature_report(0x0A)?;
        if data.len() < 6 {
            return Ok(0);
        }
        Ok(u32::from_le_bytes([data[2], data[3], data[4], data[5]]))
    }

    /// Sets LCD backlight brightness (0..=100) via Feature Report 0x03, cmd 0x08
    pub fn set_brightness(&self, percent: u8) -> io::Result<()> {
        let clamped = percent.min(100);
        if self.spec.is_v2_protocol {
            self.hid.send_feature_report(&[0x03, 0x08, clamped])
        } else {
            self.hid
                .send_feature_report(&[0x05, 0x55, 0xAA, 0xD1, 0x01, clamped])
        }
    }

    /// Resets display back to Elgato logo via Feature Report 0x03, cmd 0x02
    pub fn reset(&self) -> io::Result<()> {
        if self.spec.is_v2_protocol {
            self.hid.send_feature_report(&[0x03, 0x02])
        } else {
            self.hid.send_feature_report(&[0x0B, 0x63])
        }
    }

    /// Sets hardware idle sleep timeout in seconds via Feature Report 0x03, cmd 0x0D
    pub fn set_sleep_timeout_secs(&self, seconds: u32) -> io::Result<()> {
        if self.spec.is_v2_protocol {
            let le = seconds.to_le_bytes();
            self.hid
                .send_feature_report(&[0x03, 0x0D, le[0], le[1], le[2], le[3]])
        } else {
            Ok(())
        }
    }

    /// Streams an encoded key image (JPEG for MK.2) to key index `key_index` (0..key_count).
    /// Output Report 0x02, Command 0x07:
    ///   [0] = 0x02 (Report ID)
    ///   [1] = 0x07 (Set Key Image)
    ///   [2] = key_index (u8)
    ///   [3] = is_last_chunk (0x01 if last, 0x00 otherwise)
    ///   [4..6] = chunk_len (u16 LE)
    ///   [6..8] = chunk_index (u16 LE)
    ///   [8..]  = image bytes (padded to output_report_len = 1024 bytes)
    pub fn write_key_image(&self, key_index: usize, encoded_image: &[u8]) -> io::Result<()> {
        if key_index >= self.spec.key_count() {
            return Err(io::Error::new(
                io::ErrorKind::InvalidInput,
                "key_index out of bounds",
            ));
        }
        let report_len = self.hid.info.output_report_len.max(1024);
        let header_len = 8usize;
        let max_payload = report_len - header_len;

        let mut offset = 0usize;
        let mut page: u16 = 0;
        let mut packet = vec![0u8; report_len];

        loop {
            let remaining = encoded_image.len().saturating_sub(offset);
            let chunk_len = remaining.min(max_payload);
            let is_last = offset + chunk_len >= encoded_image.len();

            packet.fill(0);
            packet[0] = 0x02;
            packet[1] = 0x07;
            packet[2] = key_index as u8;
            packet[3] = if is_last { 1 } else { 0 };
            let len_le = (chunk_len as u16).to_le_bytes();
            packet[4] = len_le[0];
            packet[5] = len_le[1];
            let page_le = page.to_le_bytes();
            packet[6] = page_le[0];
            packet[7] = page_le[1];

            if chunk_len > 0 {
                packet[header_len..header_len + chunk_len]
                    .copy_from_slice(&encoded_image[offset..offset + chunk_len]);
            }

            self.hid.write_report(&packet)?;

            offset += chunk_len;
            page = page.wrapping_add(1);
            if is_last {
                break;
            }
        }
        Ok(())
    }

    /// Streams a full-panel background image (480x272 JPEG for MK.2) via Report 0x02, cmd 0x08.
    #[allow(dead_code)]
    pub fn write_background_image(&self, encoded_jpeg: &[u8]) -> io::Result<()> {
        if !self.spec.is_v2_protocol {
            return Ok(());
        }
        let report_len = self.hid.info.output_report_len.max(1024);
        let header_len = 8usize;
        let max_payload = report_len - header_len;

        let mut offset = 0usize;
        let mut page: u16 = 0;
        let mut packet = vec![0u8; report_len];

        loop {
            let remaining = encoded_jpeg.len().saturating_sub(offset);
            let chunk_len = remaining.min(max_payload);
            let is_last = offset + chunk_len >= encoded_jpeg.len();

            packet.fill(0);
            packet[0] = 0x02;
            packet[1] = 0x08;
            packet[2] = if is_last { 1 } else { 0 };
            let page_le = page.to_le_bytes();
            packet[3] = page_le[0];
            packet[4] = page_le[1];
            let len_le = (chunk_len as u16).to_le_bytes();
            packet[5] = len_le[0];
            packet[6] = len_le[1];
            packet[7] = 0x00;

            if chunk_len > 0 {
                packet[header_len..header_len + chunk_len]
                    .copy_from_slice(&encoded_jpeg[offset..offset + chunk_len]);
            }

            self.hid.write_report(&packet)?;

            offset += chunk_len;
            page = page.wrapping_add(1);
            if is_last {
                break;
            }
        }
        Ok(())
    }

    /// Polls for key state change events with a timeout in ms.
    pub fn poll_events(&mut self, timeout_ms: u32) -> io::Result<Vec<DeckEvent>> {
        let Some(buf) = self.hid.read_report_timeout(timeout_ms)? else {
            return Ok(Vec::new());
        };
        let mut events = Vec::new();
        // MK.2 / v2 input report:
        // [0] = 0x01 (Report ID)
        // [1] = 0x00 (Key event)
        // [2..4] = key count (u16 LE, e.g. 0x0F, 0x00 for 15 keys)
        // [4..4+key_count] = 0x00 (released) or 0x01 (pressed)
        if buf.len() >= self.spec.key_state_offset + self.spec.key_count() && buf[0] == 0x01 {
            if self.spec.is_v2_protocol && buf[1] != 0x00 {
                return Ok(events);
            }
            for i in 0..self.spec.key_count() {
                let pressed = buf[self.spec.key_state_offset + i] != 0;
                if pressed != self.last_keys[i] {
                    self.last_keys[i] = pressed;
                    events.push(if pressed {
                        DeckEvent::KeyDown(i)
                    } else {
                        DeckEvent::KeyUp(i)
                    });
                }
            }
        }
        Ok(events)
    }
}

fn extract_ascii(bytes: &[u8]) -> String {
    let end = bytes.iter().position(|&b| b == 0).unwrap_or(bytes.len());
    String::from_utf8_lossy(&bytes[..end]).trim().to_string()
}
