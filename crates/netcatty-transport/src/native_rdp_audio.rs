//! RDPSND wave blocks normalized to signed 16-bit 48 kHz stereo for the
//! local audio sink and WebM recorder. The server can use any supported codec.
use super::RemoteDesktopEvent;
use ironrdp_rdpsnd::{
    client::RdpsndClientHandler,
    codec::AudioDecoder,
    pdu::{AudioFormat, AudioFormatFlags, PitchPdu, VolumePdu},
};
use std::borrow::Cow;
#[derive(Debug)]
pub(super) struct AudioHandler {
    pub events: async_channel::Sender<RemoteDesktopEvent>,
    phase: usize,
    rate: u32,
    left_gain: f32,
    right_gain: f32,
}
impl AudioHandler {
    pub fn new(events: async_channel::Sender<RemoteDesktopEvent>) -> Self {
        Self {
            events,
            phase: 0,
            rate: 0,
            left_gain: 1.0,
            right_gain: 1.0,
        }
    }
}
impl RdpsndClientHandler for AudioHandler {
    fn get_flags(&self) -> AudioFormatFlags {
        AudioFormatFlags::ALIVE | AudioFormatFlags::VOLUME
    }
    fn get_formats(&self) -> &[AudioFormat] {
        &[]
    }
    fn choose_formats(&self, formats: &[AudioFormat]) -> Vec<AudioFormat> {
        formats
            .iter()
            .filter(|f| {
                (8000..=96000).contains(&f.n_samples_per_sec)
                    && matches!(f.n_channels, 1 | 2)
                    && AudioDecoder::supports(f)
            })
            .cloned()
            .collect()
    }
    fn wave(&mut self, format: &AudioFormat, _timestamp: u32, data: Cow<'_, [u8]>) {
        if data.is_empty()
            || data.len() > 1024 * 1024
            || !matches!(format.n_channels, 1 | 2)
            || !(8000..=96000).contains(&format.n_samples_per_sec)
        {
            return;
        }
        let Ok(mut decoder) = AudioDecoder::new(format) else {
            return;
        };
        let mut raw = Vec::new();
        if decoder.decode(&data, &mut raw).is_err() {
            return;
        }
        let channels = usize::from(format.n_channels);
        let frames = raw.len() / channels;
        if frames == 0 {
            return;
        }
        if self.rate != format.n_samples_per_sec {
            self.rate = format.n_samples_per_sec;
            self.phase = 0;
        }
        let gains = [self.left_gain, self.right_gain];
        let mut out = Vec::with_capacity(frames * 48000 / self.rate as usize * 4);
        while self.phase / 48000 < frames {
            let i = self.phase / 48000;
            let next = (i + 1).min(frames - 1);
            let t = (self.phase % 48000) as i64;
            for (out_ch, channel) in [0, channels - 1].into_iter().enumerate() {
                let a = i64::from(raw[i * channels + channel]);
                let b = i64::from(raw[next * channels + channel]);
                let interpolated = (a * (48000 - t) + b * t) / 48000;
                let value = ((interpolated as f32) * gains[out_ch])
                    .round()
                    .clamp(f32::from(i16::MIN), f32::from(i16::MAX)) as i16;
                out.extend_from_slice(&value.to_le_bytes());
            }
            self.phase += self.rate as usize;
        }
        self.phase -= frames * 48000;
        let _ = self
            .events
            .try_send(RemoteDesktopEvent::Audio(bytes::Bytes::from(out)));
    }
    fn set_volume(&mut self, volume: VolumePdu) {
        self.left_gain = f32::from(volume.volume_left) / f32::from(u16::MAX);
        self.right_gain = f32::from(volume.volume_right) / f32::from(u16::MAX);
    }
    fn set_pitch(&mut self, _pitch: PitchPdu) {}
    fn close(&mut self) {
        self.phase = 0;
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use ironrdp_rdpsnd::pdu::WaveFormat;

    #[test]
    fn training_confirm_echoes_the_server_timestamp_and_pack_size() {
        use ironrdp_core::encode_vec;
        use ironrdp_dvc::DvcProcessor;
        use ironrdp_rdpsnd::client::RdpsndDvc;
        use ironrdp_rdpsnd::pdu::{ServerAudioFormatPdu, ServerAudioOutputPdu, Version};

        let (tx, _rx) = async_channel::bounded(1);
        let mut channel = RdpsndDvc::new(Box::new(AudioHandler::new(tx)));
        let formats = ServerAudioOutputPdu::AudioFormat(ServerAudioFormatPdu {
            version: Version::V8,
            formats: vec![],
        });
        // FreeRDP appends wPackSize data bytes; MS-RDPEA counts the headers too.
        for (pack_size, data_len) in [(1024u16, 1024u16), (1024, 1016), (73, 65), (0, 0)] {
            channel.start(9).unwrap();
            channel.process(9, &encode_vec(&formats).unwrap()).unwrap();
            let mut training = vec![0x06, 0]; // SNDC_TRAINING
            training.extend((data_len + 4).to_le_bytes());
            training.extend(0x1234u16.to_le_bytes());
            training.extend(pack_size.to_le_bytes());
            training.resize(8 + usize::from(data_len), 0);
            let replies = channel.process(9, &training).unwrap();
            assert_eq!(replies.len(), 1);
            let confirm = encode_vec(replies[0].as_ref()).unwrap();
            assert_eq!(&confirm[..4], &[0x06, 0, 4, 0]);
            assert_eq!(&confirm[4..], &training[4..8]);
        }
    }

    #[test]
    fn resolves_server_audio_formats_and_converts_mono_samples_to_48k_stereo() {
        let (tx, rx) = async_channel::bounded(2);
        let mut handler = AudioHandler::new(tx);
        let format = AudioFormat {
            format: WaveFormat::PCM,
            n_channels: 1,
            n_samples_per_sec: 24000,
            n_avg_bytes_per_sec: 48000,
            n_block_align: 2,
            bits_per_sample: 16,
            data: None,
        };
        let bad = AudioFormat {
            n_channels: 0,
            ..format.clone()
        };
        assert_eq!(
            handler.choose_formats(&[bad, format.clone()]),
            vec![format.clone()]
        );
        let bytes: Vec<_> = [0i16, 1000, 2000]
            .into_iter()
            .flat_map(i16::to_le_bytes)
            .collect();
        handler.wave(&format, 200, bytes.into());
        let RemoteDesktopEvent::Audio(data) = rx.try_recv().unwrap() else {
            panic!("audio data")
        };
        let samples: Vec<_> = data
            .chunks_exact(2)
            .map(|p| i16::from_le_bytes([p[0], p[1]]))
            .collect();
        assert_eq!(
            samples,
            vec![0, 0, 500, 500, 1000, 1000, 1500, 1500, 2000, 2000, 2000, 2000]
        );
    }

    #[test]
    fn set_volume_scales_left_and_right_channels_independently() {
        let (tx, rx) = async_channel::bounded(4);
        let mut handler = AudioHandler::new(tx);
        let format = AudioFormat {
            format: WaveFormat::PCM,
            n_channels: 1,
            n_samples_per_sec: 48000,
            n_avg_bytes_per_sec: 96000,
            n_block_align: 2,
            bits_per_sample: 16,
            data: None,
        };
        let pcm: Vec<u8> = [2000i16, -2000i16]
            .into_iter()
            .flat_map(i16::to_le_bytes)
            .collect();

        // Mute both channels
        handler.set_volume(VolumePdu {
            volume_left: 0,
            volume_right: 0,
        });
        handler.wave(&format, 1, pcm.clone().into());
        let RemoteDesktopEvent::Audio(muted) = rx.try_recv().unwrap() else {
            panic!("audio data")
        };
        let muted_samples: Vec<i16> = muted
            .chunks_exact(2)
            .map(|p| i16::from_le_bytes([p[0], p[1]]))
            .collect();
        assert_eq!(muted_samples, vec![0, 0, 0, 0]);

        // Left 50% (0x8000), right 100% (0xFFFF)
        handler.set_volume(VolumePdu {
            volume_left: 0x8000,
            volume_right: u16::MAX,
        });
        handler.wave(&format, 2, pcm.into());
        let RemoteDesktopEvent::Audio(scaled) = rx.try_recv().unwrap() else {
            panic!("audio data")
        };
        let scaled_samples: Vec<i16> = scaled
            .chunks_exact(2)
            .map(|p| i16::from_le_bytes([p[0], p[1]]))
            .collect();
        assert_eq!(scaled_samples, vec![1000, 2000, -1000, -2000]);
    }
}
