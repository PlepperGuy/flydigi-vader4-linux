use std::collections::BTreeMap;
use std::time::{Duration, Instant};

use super::{ControllerTransport, encode_global_setting_codes, reassemble_chunks};
use crate::model::{ConnectionMode, DeviceInfo, Slot};
use crate::protocol::frame::{self, xinput};
use crate::protocol::{
    CHUNK_DATA_LEN, GlobalSettings, NEW_LED_LEN, NEW_LED_PACKAGES, PID_XINPUT, RESPONSE_LEN,
    RawFlashBlob, V31_CONFIG_READ_LEN, V31_CONFIG_WRITE_LEN, V31_READ_PACKAGES,
    V31_WRITE_PACKAGES, VID_XINPUT, is_vader4_device_id,
};
use crate::{Error, Result};

const READ_TIMEOUT: Duration = Duration::from_millis(100);
const QUERY_TIMEOUT: Duration = Duration::from_millis(1200);
const TRANSFER_TIMEOUT: Duration = Duration::from_millis(3000);
const CHUNK_ACK_TIMEOUT: Duration = Duration::from_millis(400);
#[cfg(not(test))]
const CONFIG_TO_LED_SETTLE: Duration = Duration::from_millis(500);
#[cfg(test)]
const CONFIG_TO_LED_SETTLE: Duration = Duration::from_millis(0);

/// Low-level interrupt pipe abstraction for wired XInput (`0xA5`) communication.
pub trait XInputPipe {
    fn write_cmd(&mut self, packet: &[u8]) -> Result<()>;
    fn read_report(&mut self, timeout: Duration) -> Result<Option<[u8; RESPONSE_LEN]>>;
}

/// Platform-independent wired XInput session over any [`XInputPipe`].
pub struct XInputSession<P: XInputPipe> {
    pipe: P,
    info: DeviceInfo,
    last_written_slot: Slot,
}

impl<P: XInputPipe> XInputSession<P> {
    /// Wraps `pipe` and queries initial controller metadata (`GamePadInfo`).
    pub fn new(pipe: P, serial: Option<String>) -> Self {
        let mut session = Self {
            pipe,
            info: DeviceInfo {
                model: "Flydigi Vader 4 Pro".to_string(),
                firmware_version: "unknown".to_string(),
                active_slot: Slot::Slot1,
                mode: ConnectionMode::WiredXInput,
                serial,
                vid: VID_XINPUT,
                pid: PID_XINPUT,
            },
            last_written_slot: Slot::Slot1,
        };
        session.query_device_metadata();
        session
    }

    fn query_device_metadata(&mut self) {
        if self.send_safe(&xinput::cmd_gamepad_info()).is_ok() {
            let deadline = Instant::now() + QUERY_TIMEOUT;
            while Instant::now() < deadline {
                if let Ok(Some(resp)) = self.read_packet() {
                    if let xinput::XInputResponse::GamePadInfo {
                        device_id,
                        fw_major,
                        fw_minor,
                        active_slot_idx,
                        ..
                    } = resp
                    {
                        self.info.firmware_version = format!(
                            "{}.{}.{}.{}",
                            fw_minor >> 4,
                            fw_minor & 0x0F,
                            fw_major >> 4,
                            fw_major & 0x0F
                        );
                        if !is_vader4_device_id(device_id) {
                            self.info.model =
                                format!("Flydigi Controller (DeviceId {device_id})");
                        }
                        if let Ok(slot) = Slot::try_from(active_slot_idx.saturating_add(1)) {
                            self.info.active_slot = slot;
                            self.last_written_slot = slot;
                        }
                        break;
                    }
                }
            }
        }
    }

    fn send_safe(&mut self, packet: &[u8]) -> Result<()> {
        frame::validate_safe_command(packet)?;
        self.pipe.write_cmd(packet)
    }

    fn read_packet(&mut self) -> Result<Option<xinput::XInputResponse>> {
        let Some(buf) = self.pipe.read_report(READ_TIMEOUT)? else {
            return Ok(None);
        };
        Ok(xinput::parse_response(&buf))
    }

    fn await_ack<F>(&mut self, timeout: Duration, mut pred: F) -> Result<()>
    where
        F: FnMut(&xinput::XInputResponse) -> bool,
    {
        let deadline = Instant::now() + timeout;
        while Instant::now() < deadline {
            if let Some(resp) = self.read_packet()? {
                if pred(&resp) {
                    return Ok(());
                }
            }
        }
        Err(Error::Transport(
            "timed out waiting for wired XInput acknowledgment".into(),
        ))
    }

    fn send_chunk_with_retry<F>(
        &mut self,
        label: &str,
        pkg_idx: u8,
        packet: &[u8],
        mut is_ack: F,
    ) -> Result<()>
    where
        F: FnMut(&xinput::XInputResponse) -> bool,
    {
        for _retry in 0..3 {
            self.send_safe(packet)?;
            if self.await_ack(CHUNK_ACK_TIMEOUT, &mut is_ack).is_ok() {
                return Ok(());
            }
        }
        Err(Error::Transport(format!(
            "failed writing XInput {label} chunk {pkg_idx}"
        )))
    }
}

impl<P: XInputPipe> ControllerTransport for XInputSession<P> {
    fn device_info(&self) -> Result<DeviceInfo> {
        Ok(self.info.clone())
    }

    fn read_raw_slot(&mut self, slot: Slot) -> Result<RawFlashBlob> {
        let slot_idx = slot.as_u8() - 1;
        self.send_safe(&xinput::cmd_read_config(slot_idx))?;

        let mut cfg_chunks: BTreeMap<u8, [u8; CHUNK_DATA_LEN]> = BTreeMap::new();
        let deadline = Instant::now() + TRANSFER_TIMEOUT;
        let mut last_rx = Instant::now();
        while Instant::now() < deadline {
            if let Some(xinput::XInputResponse::ConfigChunk { pkg_idx, data }) =
                self.read_packet()?
            {
                cfg_chunks.insert(pkg_idx, data);
                last_rx = Instant::now();
                if cfg_chunks.len() >= V31_READ_PACKAGES {
                    break;
                }
            } else if cfg_chunks.len() >= V31_WRITE_PACKAGES
                && last_rx.elapsed() >= Duration::from_millis(250)
            {
                break;
            }
        }
        let config_bytes = reassemble_chunks(&cfg_chunks, V31_WRITE_PACKAGES, "config")?;

        self.send_safe(&xinput::cmd_read_led(slot_idx))?;
        let mut led_chunks: BTreeMap<u8, [u8; CHUNK_DATA_LEN]> = BTreeMap::new();
        let led_deadline = Instant::now() + TRANSFER_TIMEOUT;
        while Instant::now() < led_deadline {
            if let Some(xinput::XInputResponse::LedChunk { pkg_idx, data }) = self.read_packet()? {
                led_chunks.insert(pkg_idx, data);
                if led_chunks.len() >= NEW_LED_PACKAGES {
                    break;
                }
            }
        }

        if led_chunks.len() >= NEW_LED_PACKAGES {
            let led_bytes = reassemble_chunks(&led_chunks, NEW_LED_PACKAGES, "LED")?;
            Ok(RawFlashBlob::with_led(config_bytes, led_bytes))
        } else {
            Ok(RawFlashBlob::new(config_bytes))
        }
    }

    fn write_raw_slot(&mut self, slot: Slot, blob: &RawFlashBlob) -> Result<()> {
        if blob.bytes.len() < V31_CONFIG_WRITE_LEN {
            return Err(Error::Protocol(format!(
                "cannot write {} config bytes; expected at least {V31_CONFIG_WRITE_LEN}",
                blob.bytes.len()
            )));
        }

        let write_len = if blob.bytes.len() >= V31_CONFIG_READ_LEN {
            V31_CONFIG_READ_LEN
        } else {
            V31_CONFIG_WRITE_LEN
        };
        let pkg_count = (write_len / CHUNK_DATA_LEN) as u8;
        let slot_idx = slot.as_u8() - 1;
        self.send_safe(&xinput::cmd_start_write_config(pkg_count, slot_idx))?;
        self.await_ack(QUERY_TIMEOUT, |r| {
            matches!(r, xinput::XInputResponse::StartWriteConfigAck)
        })?;

        for (idx, slice) in blob.bytes[..write_len]
            .chunks_exact(CHUNK_DATA_LEN)
            .enumerate()
        {
            let mut chunk = [0u8; CHUNK_DATA_LEN];
            chunk.copy_from_slice(slice);
            let pkg_idx = idx as u8;
            let expected_ack = pkg_idx.saturating_add(1);
            let pkt = xinput::cmd_write_config_chunk(pkg_idx, &chunk);
            self.send_chunk_with_retry("config", pkg_idx, &pkt, |r| {
                matches!(r, xinput::XInputResponse::WriteConfigChunkAck { pkg_idx: p } if *p == expected_ack)
            })?;
        }

        if let Some(led) = &blob.led_bytes {
            if led.len() == NEW_LED_LEN {
                if !CONFIG_TO_LED_SETTLE.is_zero() {
                    std::thread::sleep(CONFIG_TO_LED_SETTLE);
                }
                self.send_safe(&xinput::cmd_start_write_led(
                    slot_idx,
                    NEW_LED_PACKAGES as u8,
                ))?;
                self.await_ack(QUERY_TIMEOUT, |r| {
                    matches!(r, xinput::XInputResponse::StartWriteLedAck)
                })?;

                for (idx, slice) in led.chunks_exact(CHUNK_DATA_LEN).enumerate() {
                    let mut chunk = [0u8; CHUNK_DATA_LEN];
                    chunk.copy_from_slice(slice);
                    let pkg_idx = idx as u8;
                    let expected_ack = pkg_idx.saturating_add(1);
                    let pkt = xinput::cmd_write_led_chunk(pkg_idx, &chunk);
                    self.send_chunk_with_retry("LED", pkg_idx, &pkt, |r| {
                        matches!(r, xinput::XInputResponse::WriteLedChunkAck { pkg_idx: p } if *p == expected_ack)
                    })?;
                }
            }
        }

        self.last_written_slot = slot;
        Ok(())
    }

    fn save_flash(&mut self) -> Result<()> {
        self.send_safe(&xinput::cmd_open_key_map())?;
        self.send_safe(&xinput::cmd_close_macro())?;
        Ok(())
    }

    fn set_active_slot(&mut self, slot: Slot) -> Result<()> {
        let slot_idx = slot.as_u8() - 1;
        self.send_safe(&xinput::cmd_switch_config(slot_idx))?;
        let deadline = Instant::now() + QUERY_TIMEOUT;
        while Instant::now() < deadline {
            if let Some(xinput::XInputResponse::SwitchConfigAck { ok }) = self.read_packet()? {
                return if ok {
                    self.info.active_slot = slot;
                    Ok(())
                } else {
                    Err(Error::Transport(format!(
                        "controller rejected switching to {slot}"
                    )))
                };
            }
        }
        Err(Error::Transport(format!(
            "timed out switching to {slot}"
        )))
    }

    fn read_global_settings(&mut self) -> Result<Option<GlobalSettings>> {
        self.send_safe(&xinput::cmd_get_func_config())?;
        let deadline = Instant::now() + QUERY_TIMEOUT;
        while Instant::now() < deadline {
            if let Some(xinput::XInputResponse::FuncSettings { raw }) = self.read_packet()? {
                return Ok(Some(GlobalSettings::from_bytes(&raw)));
            }
        }
        Ok(None)
    }

    fn write_global_settings(&mut self, settings: &GlobalSettings) -> Result<()> {
        let (rate_wire, res_wire) = encode_global_setting_codes(settings)?;
        let cmds = [
            xinput::cmd_set_func_config(8, u8::from(!settings.trigger_anti_jitter)),
            xinput::cmd_set_func_config(9, u8::from(!settings.stick_auto_correct)),
            xinput::cmd_set_func_config(10, rate_wire),
            xinput::cmd_set_func_config(11, res_wire),
            xinput::cmd_set_func_config(13, settings.stick_center_sensitivity),
            xinput::cmd_set_func_config(14, u8::from(!settings.stick_rebounce_algorithm)),
            xinput::cmd_set_func_config(16, settings.round_type),
            xinput::cmd_set_sleep_time(settings.sleep_timeout_min),
        ];
        for cmd in cmds {
            self.send_safe(&cmd)?;
        }
        Ok(())
    }
}

/// Linux libusb (`rusb`) Interrupt OUT/IN pipe for wired XInput (`045E:028E`, `FLYDIGI_VADER4`).
#[cfg(all(target_os = "linux", feature = "usb"))]
pub struct RusbXInputPipe {
    handle: rusb::DeviceHandle<rusb::Context>,
    ep_in: u8,
    ep_out: u8,
    iface: u8,
}

#[cfg(all(target_os = "linux", feature = "usb"))]
impl RusbXInputPipe {
    /// Discovers the wired Vader 4 Pro XInput interface via libusb and claims interface 0.
    pub fn open() -> Result<(Self, Option<String>)> {
        use rusb::{Direction, TransferType, UsbContext};

        use crate::protocol::is_vader4_xinput_serial;

        let ctx = rusb::Context::new().map_err(|e| Error::Transport(e.to_string()))?;
        let devices = ctx.devices().map_err(|e| Error::Transport(e.to_string()))?;
        let mut last_err: Option<Error> = None;

        for dev in devices.iter() {
            let Ok(desc) = dev.device_descriptor() else {
                continue;
            };
            if desc.vendor_id() != VID_XINPUT || desc.product_id() != PID_XINPUT {
                continue;
            }
            let handle = match dev.open() {
                Ok(handle) => handle,
                Err(e) => {
                    last_err = Some(Error::Transport(e.to_string()));
                    continue;
                }
            };
            let serial = handle
                .read_serial_number_string_ascii(&desc)
                .ok();
            if !serial
                .as_deref()
                .is_some_and(is_vader4_xinput_serial)
            {
                continue;
            }

            let config = dev
                .active_config_descriptor()
                .map_err(|e| Error::Transport(e.to_string()))?;
            let iface = 0u8;
            let mut ep_in = None;
            let mut ep_out = None;
            for interface in config.interfaces() {
                if interface.number() != iface {
                    continue;
                }
                for iface_desc in interface.descriptors() {
                    for ep in iface_desc.endpoint_descriptors() {
                        if ep.transfer_type() == TransferType::Interrupt {
                            match ep.direction() {
                                Direction::In if ep_in.is_none() => ep_in = Some(ep.address()),
                                Direction::Out if ep_out.is_none() => ep_out = Some(ep.address()),
                                _ => {}
                            }
                        }
                    }
                }
            }
            let (Some(ep_in), Some(ep_out)) = (ep_in, ep_out) else {
                continue;
            };

            let _ = handle.set_auto_detach_kernel_driver(true);
            handle
                .claim_interface(iface)
                .map_err(|e| Error::Transport(e.to_string()))?;

            return Ok((
                Self {
                    handle,
                    ep_in,
                    ep_out,
                    iface,
                },
                serial,
            ));
        }

        Err(last_err.unwrap_or(Error::DeviceNotFound))
    }
}

#[cfg(all(target_os = "linux", feature = "usb"))]
impl XInputPipe for RusbXInputPipe {
    fn write_cmd(&mut self, packet: &[u8]) -> Result<()> {
        let written = self
            .handle
            .write_interrupt(self.ep_out, packet, Duration::from_millis(500))
            .map_err(|e| Error::Transport(e.to_string()))?;
        if written == 0 {
            return Err(Error::Transport(
                "zero bytes written to libusb interrupt endpoint".into(),
            ));
        }
        Ok(())
    }

    fn read_report(&mut self, timeout: Duration) -> Result<Option<[u8; RESPONSE_LEN]>> {
        let mut buf = [0u8; 64];
        match self.handle.read_interrupt(self.ep_in, &mut buf, timeout) {
            Ok(n) if n >= RESPONSE_LEN => {
                let mut out = [0u8; RESPONSE_LEN];
                out.copy_from_slice(&buf[..RESPONSE_LEN]);
                Ok(Some(out))
            }
            Ok(_) => Ok(None),
            Err(rusb::Error::Timeout) => Ok(None),
            Err(e) => Err(Error::Transport(e.to_string())),
        }
    }
}

#[cfg(all(target_os = "linux", feature = "usb"))]
impl Drop for RusbXInputPipe {
    fn drop(&mut self) {
        let _ = self.handle.release_interface(self.iface);
    }
}

#[cfg(test)]
mod tests {
    use std::collections::VecDeque;

    use super::*;
    use crate::protocol::{DEVICE_ID_VADER4, XINPUT_PREFIX};

    struct MockXInputPipe {
        tx_log: Vec<Vec<u8>>,
        rx_queue: VecDeque<[u8; RESPONSE_LEN]>,
    }

    impl MockXInputPipe {
        fn new() -> Self {
            Self {
                tx_log: Vec::new(),
                rx_queue: VecDeque::new(),
            }
        }

        fn push_resp(&mut self, sub_cmd: u8, payload: &[u8]) {
            let mut pkt = [0u8; RESPONSE_LEN];
            pkt[14] = XINPUT_PREFIX;
            pkt[15] = sub_cmd;
            let len = payload.len().min(RESPONSE_LEN - 16);
            pkt[16..16 + len].copy_from_slice(&payload[..len]);
            self.rx_queue.push_back(pkt);
        }
    }

    impl XInputPipe for MockXInputPipe {
        fn write_cmd(&mut self, packet: &[u8]) -> Result<()> {
            let cmd = packet.to_vec();
            let sub = cmd[1];
            match sub {
                16 => self.push_resp(
                    16,
                    &[DEVICE_ID_VADER4, 0xAA, 0xBB, 0xCC, 0xDD, 0x59, 0x69, 100, 1, 1, 1, 2],
                ),
                33 => {
                    for idx in 0..V31_READ_PACKAGES as u8 {
                        let mut p = [idx; 11];
                        p[0] = idx;
                        self.push_resp(34, &p);
                    }
                }
                38 => {
                    for idx in 0..NEW_LED_PACKAGES as u8 {
                        let mut p = [idx.wrapping_add(10); 11];
                        p[0] = idx;
                        self.push_resp(39, &p);
                    }
                }
                37 => self.push_resp(37, &[]),
                36 => self.push_resp(36, &[cmd[13].saturating_add(1)]),
                42 => self.push_resp(42, &[]),
                41 => self.push_resp(41, &[cmd[13].saturating_add(1)]),
                80 => match cmd[2] {
                    2 => self.push_resp(80, &[2, 0x00, 0x2A, cmd[3]]),
                    3 => self.push_resp(80, &[3, 1]),
                    5 => self.push_resp(80, &[5, 0]),
                    7 => self.push_resp(80, &[7, 1, 0, 0, 15, 1, 2, 3, 14, 0, 1]),
                    _ => {}
                },
                _ => {}
            }
            self.tx_log.push(cmd);
            Ok(())
        }

        fn read_report(&mut self, _timeout: Duration) -> Result<Option<[u8; RESPONSE_LEN]>> {
            Ok(self.rx_queue.pop_front())
        }
    }

    #[test]
    fn xinput_session_reads_writes_saves_switches_and_configures_global() {
        let pipe = MockXInputPipe::new();
        let mut session = XInputSession::new(pipe, Some("FLYDIGI_VADER4".into()));

        let info = session.device_info().expect("device_info");
        assert_eq!(info.mode, ConnectionMode::WiredXInput);
        assert_eq!(info.firmware_version, "6.9.5.9");
        assert_eq!(info.active_slot, Slot::Slot3);

        let blob = session.read_raw_slot(Slot::Slot2).expect("read_raw_slot");
        assert_eq!(blob.bytes.len(), V31_READ_PACKAGES * CHUNK_DATA_LEN);
        assert_eq!(blob.bytes[0], 0);
        assert_eq!(blob.bytes[830], 83);
        assert_eq!(blob.led_bytes.as_ref().map(Vec::len), Some(NEW_LED_LEN));

        session
            .write_raw_slot(Slot::Slot2, &blob)
            .expect("write_raw_slot");
        let start_pkt = session
            .pipe
            .tx_log
            .iter()
            .find(|p| p[1] == 37)
            .expect("start write packet");
        assert_eq!(start_pkt[2], V31_READ_PACKAGES as u8);
        session.save_flash().expect("save_flash");

        // Verify OpenKeyMap (24, 2) + CloseMacro (25) finalization on full write
        assert!(session.pipe.tx_log.iter().any(|p| p[1] == 24 && p[2] == 2));
        assert!(session.pipe.tx_log.iter().any(|p| p[1] == 25));

        session.set_active_slot(Slot::Slot4).expect("set_active_slot");
        assert_eq!(session.device_info().unwrap().active_slot, Slot::Slot4);

        let gs = session
            .read_global_settings()
            .expect("read_global_settings")
            .expect("Some(gs)");
        assert_eq!(gs.polling_rate_hz, 500);
        assert_eq!(gs.stick_resolution_bits, 12);

        session
            .write_global_settings(&gs)
            .expect("write_global_settings");
        assert!(session.pipe.tx_log.iter().any(|p| p[1] == 80 && p[2] == 10 && p[3] == 2));
        assert!(session.pipe.tx_log.iter().any(|p| p[1] == 48 && p[2] == 5 && p[3] == 15));
    }
}
