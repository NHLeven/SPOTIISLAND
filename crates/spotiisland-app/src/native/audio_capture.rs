#![cfg_attr(not(windows), allow(dead_code))]
//! WASAPI system loopback audio capture feeding [`SpectrumAnalyzer`] (16-band visualizer)
//! and [`VocalActivityDetector`] (center-channel vocal formant + syllable onset karaoke tracker).

use std::sync::atomic::{AtomicBool, AtomicI64, Ordering};
use std::sync::Arc;
use std::thread::JoinHandle;

use spotiisland_core::audio::spectrum::BAND_COUNT;
use spotiisland_core::audio::{SpectrumAnalyzer, VocalActivityDetector, VocalFrameMetrics};

use crate::native::process_watcher::utc_now_ms;

/// Background WASAPI loopback capture feeding the 16-band FFT spectrum and vocal activity detector.
pub struct AudioCapture {
    analyzer: Arc<SpectrumAnalyzer>,
    vocal_detector: Arc<VocalActivityDetector>,
    active: Arc<AtomicBool>,
    shutdown: Arc<AtomicBool>,
    last_audio_utc_ms: Arc<AtomicI64>,
    worker: Option<JoinHandle<()>>,
}

impl Default for AudioCapture {
    fn default() -> Self {
        Self::new()
    }
}

impl AudioCapture {
    pub fn new() -> Self {
        let analyzer = Arc::new(SpectrumAnalyzer::new());
        let vocal_detector = Arc::new(VocalActivityDetector::new());
        let active = Arc::new(AtomicBool::new(false));
        let shutdown = Arc::new(AtomicBool::new(false));
        let last_audio_utc_ms = Arc::new(AtomicI64::new(0));

        let worker = {
            let analyzer = Arc::clone(&analyzer);
            let vocal_detector = Arc::clone(&vocal_detector);
            let active = Arc::clone(&active);
            let shutdown = Arc::clone(&shutdown);
            let last_audio_utc_ms = Arc::clone(&last_audio_utc_ms);

            std::thread::Builder::new()
                .name("spotiisland-wasapi-loopback".to_string())
                .spawn(move || {
                    #[cfg(windows)]
                    {
                        win_impl::run_capture_loop(
                            analyzer,
                            vocal_detector,
                            active,
                            shutdown,
                            last_audio_utc_ms,
                        );
                    }
                    #[cfg(not(windows))]
                    {
                        let _ = (analyzer, vocal_detector, active, last_audio_utc_ms);
                        while !shutdown.load(Ordering::Acquire) {
                            std::thread::sleep(std::time::Duration::from_millis(200));
                        }
                    }
                })
                .ok()
        };

        Self {
            analyzer,
            vocal_detector,
            active,
            shutdown,
            last_audio_utc_ms,
            worker,
        }
    }

    /// Starts or pauses WASAPI loopback capture (call with `true` while Spotify is playing
    /// and the Island is visible; `false` when paused or hidden to save CPU).
    pub fn set_active(&self, enabled: bool) {
        let prev = self.active.swap(enabled, Ordering::AcqRel);
        if prev && !enabled {
            self.analyzer.decay_toward_silence(0.0);
            self.vocal_detector.decay_toward_silence(0.0);
        }
    }

    pub fn is_active(&self) -> bool {
        self.active.load(Ordering::Acquire)
    }

    /// Copies the 16-band spectrum levels (`0.0..=1.0`) into `destination`, applying smooth
    /// decay toward silence whenever playback is paused or no recent audio arrived.
    pub fn get_levels(&self, destination: &mut [f64], is_playing: bool) {
        let now = utc_now_ms();
        let last_audio = self.last_audio_utc_ms.load(Ordering::Acquire);
        if !self.is_active() || !is_playing || (now - last_audio) > 120 {
            self.analyzer.decay_toward_silence(0.76);
        }
        self.analyzer.copy_band_levels(destination);
    }

    /// Convenience helper returning all 16 normalized spectrum band levels.
    pub fn levels(&self, is_playing: bool) -> [f64; BAND_COUNT] {
        let mut out = [0.0f64; BAND_COUNT];
        self.get_levels(&mut out, is_playing);
        out
    }

    /// Returns the latest center-channel vocal activity and syllable onset metrics.
    pub fn get_vocal_metrics(&self, is_playing: bool) -> VocalFrameMetrics {
        let now = utc_now_ms();
        let last_audio = self.last_audio_utc_ms.load(Ordering::Acquire);
        let has_recent_audio = self.is_active() && is_playing && (now - last_audio) <= 180;

        if !has_recent_audio {
            self.vocal_detector.decay_toward_silence(0.70);
        }

        self.vocal_detector.metrics(has_recent_audio)
    }

    pub fn stop(&mut self) {
        self.active.store(false, Ordering::Release);
        self.shutdown.store(true, Ordering::Release);
        if let Some(handle) = self.worker.take() {
            let _ = handle.join();
        }
    }
}

impl Drop for AudioCapture {
    fn drop(&mut self) {
        self.stop();
    }
}

#[cfg(windows)]
mod win_impl {
    use std::ffi::c_void;
    use std::sync::atomic::{AtomicBool, AtomicI64, Ordering};
    use std::sync::Arc;
    use std::time::Duration;

    use spotiisland_core::audio::{SpectrumAnalyzer, VocalActivityDetector};
    use windows::core::GUID;
    use windows::Win32::Media::Audio::{
        eConsole, eRender, IAudioCaptureClient, IAudioClient, IMMDeviceEnumerator,
        MMDeviceEnumerator, AUDCLNT_BUFFERFLAGS_SILENT, AUDCLNT_SHAREMODE_SHARED,
        AUDCLNT_STREAMFLAGS_LOOPBACK, WAVEFORMATEX, WAVEFORMATEXTENSIBLE,
    };
    use windows::Win32::System::Com::{
        CoCreateInstance, CoInitializeEx, CoTaskMemFree, CoUninitialize, CLSCTX_ALL,
        COINIT_MULTITHREADED,
    };

    use crate::native::process_watcher::utc_now_ms;

    const WAVE_FORMAT_IEEE_FLOAT: u16 = 3;
    const WAVE_FORMAT_EXTENSIBLE: u16 = 0xFFFE;
    // KSDATAFORMAT_SUBTYPE_IEEE_FLOAT = {00000003-0000-0010-8000-00aa00389b71}
    const KSDATAFORMAT_SUBTYPE_IEEE_FLOAT: GUID =
        GUID::from_u128(0x00000003_0000_0010_8000_00aa00389b71);

    pub fn run_capture_loop(
        analyzer: Arc<SpectrumAnalyzer>,
        vocal_detector: Arc<VocalActivityDetector>,
        active: Arc<AtomicBool>,
        shutdown: Arc<AtomicBool>,
        last_audio_utc_ms: Arc<AtomicI64>,
    ) {
        let com_inited = unsafe { CoInitializeEx(None, COINIT_MULTITHREADED).is_ok() };

        let mut mono_scratch = Vec::<f32>::with_capacity(2048);
        let mut side_scratch = Vec::<f32>::with_capacity(2048);

        while !shutdown.load(Ordering::Acquire) {
            if !active.load(Ordering::Acquire) {
                std::thread::sleep(Duration::from_millis(60));
                continue;
            }

            let ok = capture_session(
                &analyzer,
                &vocal_detector,
                &active,
                &shutdown,
                &last_audio_utc_ms,
                &mut mono_scratch,
                &mut side_scratch,
            );

            if !ok && active.load(Ordering::Acquire) && !shutdown.load(Ordering::Acquire) {
                // Device switched or unavailable: wait 1.5s in small slices before retrying.
                for _ in 0..15 {
                    if !active.load(Ordering::Acquire) || shutdown.load(Ordering::Acquire) {
                        break;
                    }
                    std::thread::sleep(Duration::from_millis(100));
                }
            }
        }

        if com_inited {
            unsafe {
                CoUninitialize();
            }
        }
    }

    fn capture_session(
        analyzer: &SpectrumAnalyzer,
        vocal_detector: &VocalActivityDetector,
        active: &AtomicBool,
        shutdown: &AtomicBool,
        last_audio_utc_ms: &AtomicI64,
        mono_scratch: &mut Vec<f32>,
        side_scratch: &mut Vec<f32>,
    ) -> bool {
        unsafe {
            let Ok(enumerator): windows::core::Result<IMMDeviceEnumerator> =
                CoCreateInstance(&MMDeviceEnumerator, None, CLSCTX_ALL)
            else {
                return false;
            };
            let Ok(device) = enumerator.GetDefaultAudioEndpoint(eRender, eConsole) else {
                return false;
            };
            let Ok(audio_client): windows::core::Result<IAudioClient> =
                device.Activate(CLSCTX_ALL, None)
            else {
                return false;
            };
            let Ok(mix_fmt_ptr) = audio_client.GetMixFormat() else {
                return false;
            };
            if mix_fmt_ptr.is_null() {
                return false;
            }

            let fmt: WAVEFORMATEX = std::ptr::read_unaligned(mix_fmt_ptr);
            let channels = (fmt.nChannels as usize).max(1);
            let sample_rate = fmt.nSamplesPerSec;
            let bits_per_sample = fmt.wBitsPerSample;
            let bytes_per_sample = (bits_per_sample / 8) as usize;
            let frame_bytes = bytes_per_sample * channels;

            let is_float = if fmt.wFormatTag == WAVE_FORMAT_IEEE_FLOAT {
                true
            } else if fmt.wFormatTag == WAVE_FORMAT_EXTENSIBLE && fmt.cbSize >= 22 {
                let ext: WAVEFORMATEXTENSIBLE =
                    std::ptr::read_unaligned(mix_fmt_ptr as *const WAVEFORMATEXTENSIBLE);
                let subformat = ext.SubFormat;
                subformat == KSDATAFORMAT_SUBTYPE_IEEE_FLOAT || bits_per_sample == 32
            } else {
                false
            };

            // 50ms shared-mode loopback buffer (100ns units).
            let init_res = audio_client.Initialize(
                AUDCLNT_SHAREMODE_SHARED,
                AUDCLNT_STREAMFLAGS_LOOPBACK,
                500_000,
                0,
                mix_fmt_ptr,
                None,
            );
            CoTaskMemFree(Some(mix_fmt_ptr as *const c_void));

            if init_res.is_err() || frame_bytes == 0 || sample_rate == 0 {
                return false;
            }

            let Ok(capture_client): windows::core::Result<IAudioCaptureClient> =
                audio_client.GetService()
            else {
                return false;
            };

            if audio_client.Start().is_err() {
                return false;
            }

            let mut session_healthy = true;
            while active.load(Ordering::Acquire) && !shutdown.load(Ordering::Acquire) {
                std::thread::sleep(Duration::from_millis(12));

                loop {
                    let packet_len = match capture_client.GetNextPacketSize() {
                        Ok(len) => len,
                        Err(_) => {
                            session_healthy = false;
                            break;
                        }
                    };
                    if packet_len == 0 {
                        break;
                    }

                    let mut data_ptr: *mut u8 = std::ptr::null_mut();
                    let mut num_frames: u32 = 0;
                    let mut flags: u32 = 0;

                    if capture_client
                        .GetBuffer(&mut data_ptr, &mut num_frames, &mut flags, None, None)
                        .is_err()
                    {
                        session_healthy = false;
                        break;
                    }

                    let is_silent = (flags & (AUDCLNT_BUFFERFLAGS_SILENT.0 as u32)) != 0;
                    let frames = num_frames as usize;

                    if frames > 0 && !data_ptr.is_null() && !is_silent {
                        let byte_len = frames * frame_bytes;
                        let buf = std::slice::from_raw_parts(data_ptr, byte_len);

                        if mono_scratch.len() < frames {
                            mono_scratch.resize(frames, 0.0);
                        }
                        if side_scratch.len() < frames {
                            side_scratch.resize(frames, 0.0);
                        }

                        let decoded = decode_pcm_to_mid_side(
                            buf,
                            frames,
                            channels,
                            bytes_per_sample,
                            frame_bytes,
                            is_float,
                            &mut mono_scratch[..frames],
                            &mut side_scratch[..frames],
                        );

                        if decoded {
                            last_audio_utc_ms.store(utc_now_ms(), Ordering::Release);
                            let mid = &mono_scratch[..frames];
                            analyzer.feed_samples(mid, sample_rate);
                            if channels >= 2 {
                                vocal_detector.feed_stereo_samples(
                                    mid,
                                    &side_scratch[..frames],
                                    sample_rate,
                                );
                            } else {
                                vocal_detector.feed_mono_samples(mid, sample_rate);
                            }
                        }
                    }

                    if capture_client.ReleaseBuffer(num_frames).is_err() {
                        session_healthy = false;
                        break;
                    }
                }

                if !session_healthy {
                    break;
                }
            }

            let _ = audio_client.Stop();
            session_healthy
        }
    }

    #[allow(clippy::too_many_arguments)]
    fn decode_pcm_to_mid_side(
        buf: &[u8],
        frames: usize,
        channels: usize,
        bytes_per_sample: usize,
        frame_bytes: usize,
        is_float: bool,
        mono_out: &mut [f32],
        side_out: &mut [f32],
    ) -> bool {
        if is_float && bytes_per_sample == 4 {
            if channels >= 2 {
                let inv_ch = 1.0 / (channels as f32);
                for f in 0..frames {
                    let off = f * frame_bytes;
                    let left = f32::from_le_bytes([
                        buf[off],
                        buf[off + 1],
                        buf[off + 2],
                        buf[off + 3],
                    ]);
                    let right = f32::from_le_bytes([
                        buf[off + 4],
                        buf[off + 5],
                        buf[off + 6],
                        buf[off + 7],
                    ]);
                    let mut sum = left + right;
                    for ch in 2..channels {
                        let co = off + ch * 4;
                        sum += f32::from_le_bytes([
                            buf[co],
                            buf[co + 1],
                            buf[co + 2],
                            buf[co + 3],
                        ]);
                    }
                    mono_out[f] = sum * inv_ch;
                    side_out[f] = (left - right) * 0.5;
                }
            } else {
                for f in 0..frames {
                    let off = f * frame_bytes;
                    mono_out[f] = f32::from_le_bytes([
                        buf[off],
                        buf[off + 1],
                        buf[off + 2],
                        buf[off + 3],
                    ]);
                }
            }
            true
        } else if bytes_per_sample == 2 {
            const INV_I16: f32 = 1.0 / 32768.0;
            if channels >= 2 {
                let inv_ch = 1.0 / (channels as f32);
                for f in 0..frames {
                    let off = f * frame_bytes;
                    let left = i16::from_le_bytes([buf[off], buf[off + 1]]) as f32 * INV_I16;
                    let right =
                        i16::from_le_bytes([buf[off + 2], buf[off + 3]]) as f32 * INV_I16;
                    let mut sum = left + right;
                    for ch in 2..channels {
                        let co = off + ch * 2;
                        sum += i16::from_le_bytes([buf[co], buf[co + 1]]) as f32 * INV_I16;
                    }
                    mono_out[f] = sum * inv_ch;
                    side_out[f] = (left - right) * 0.5;
                }
            } else {
                for f in 0..frames {
                    let off = f * frame_bytes;
                    mono_out[f] = i16::from_le_bytes([buf[off], buf[off + 1]]) as f32 * INV_I16;
                }
            }
            true
        } else {
            false
        }
    }
}
