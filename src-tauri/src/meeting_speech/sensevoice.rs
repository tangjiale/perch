use super::{acquire_engine, MeetingSpeechModel, Recognizer, SENSE_FILES};
use sherpa_onnx::{OfflineRecognizer, OfflineRecognizerConfig, OfflineSenseVoiceModelConfig};
use std::{path::Path, sync::Arc};

pub(super) fn load(path: &Path) -> Result<OfflineRecognizer, String> {
    let file = |i: usize| {
        path.join(SENSE_FILES[i].name)
            .into_os_string()
            .into_string()
            .map_err(|_| "模型路径编码无效")
    };
    let mut config = OfflineRecognizerConfig::default();
    config.model_config.sense_voice = OfflineSenseVoiceModelConfig {
        model: Some(file(0)?),
        language: Some("auto".into()),
        use_itn: true,
    };
    config.model_config.tokens = Some(file(1)?);
    config.model_config.num_threads = 2;
    OfflineRecognizer::create(&config).ok_or_else(|| "SenseVoice 模型加载失败".into())
}

// 每帧 20 毫秒。保留起音前 200 毫秒，连续静音 600 毫秒时提交。
const FRAME: usize = 320;
const EARLIEST: usize = 5 * 16000;
const LIMIT: usize = 8 * 16000;
const WINDOW: usize = 5 * FRAME;
const QUIET_POWER: f32 = 0.004 * 0.004;

fn power(audio: &[f32]) -> f32 {
    audio.iter().map(|x| x * x).sum::<f32>() / audio.len() as f32
}
#[derive(Default)]
struct Segment {
    audio: Vec<f32>,
    end: usize,
    last_voice: usize,
    voiced: usize,
}

impl Segment {
    fn push(&mut self, frame: &[f32]) -> bool {
        self.audio.extend_from_slice(frame);
        self.end += frame.len();
        if power(frame) > QUIET_POWER {
            self.last_voice = self.end;
            self.voiced += frame.len();
        } else if self.voiced == 0 && self.audio.len() > 10 * FRAME {
            self.audio.drain(..self.audio.len() - 10 * FRAME);
        }
        let silence = self.end - self.last_voice;
        self.audio.len() >= LIMIT
            || (self.voiced > 0
                && (silence >= 30 * FRAME || (self.audio.len() >= EARLIEST && silence >= WINDOW)))
    }

    // 没有明显停顿时回看最近三秒，取平均能量最低的 100 ms 中点。
    // 能量相同时偏向较晚切点，保留切点之后的全部采样给下一段。
    fn split_tail(&mut self) -> Vec<f32> {
        if self.audio.len() < LIMIT || self.end - self.last_voice >= WINDOW {
            return Vec::new();
        }
        let cut = (EARLIEST..LIMIT - WINDOW)
            .step_by(FRAME)
            .rev()
            .map(|i| (i, power(&self.audio[i..i + WINDOW])))
            .min_by(|a, b| a.1.total_cmp(&b.1))
            .unwrap()
            .0
            + 2 * FRAME;
        let tail = self.audio.split_off(cut);
        self.end -= tail.len();
        self.last_voice = self.end;
        self.voiced = 0;
        for (i, frame) in self.audio.chunks(FRAME).enumerate() {
            if power(frame) > QUIET_POWER {
                self.voiced += frame.len();
                self.last_voice = self.end - self.audio.len() + (i + 1) * FRAME;
            }
        }
        tail
    }
}

pub(crate) struct SenseVoice {
    recognizer: Arc<OfflineRecognizer>,
    pending: Vec<f32>,
    segment: Segment,
}
impl SenseVoice {
    pub(crate) fn new(path: &Path) -> Result<Self, String> {
        let Recognizer::Sense(recognizer) = acquire_engine(MeetingSpeechModel::SenseVoice, path)?
        else {
            return Err("模型类型不匹配".into());
        };
        Ok(Self {
            recognizer,
            pending: Vec::with_capacity(FRAME),
            segment: Segment::default(),
        })
    }
    pub(crate) fn feed(
        &mut self,
        mut samples: &[f32],
        finish: bool,
    ) -> Result<Vec<(i64, i64, String)>, String> {
        let mut out = Vec::new();
        while !samples.is_empty() {
            let (part, rest) = samples.split_at(samples.len().min(FRAME - self.pending.len()));
            self.pending.extend_from_slice(part);
            samples = rest;
            if self.pending.len() == FRAME {
                let cut = self.segment.push(&self.pending);
                self.pending.clear();
                if cut {
                    let tail = self.segment.split_tail();
                    self.flush(&mut out)?;
                    for frame in tail.chunks(FRAME) {
                        self.segment.push(frame);
                    }
                }
            }
        }
        if finish {
            if !self.pending.is_empty() {
                self.segment.push(&self.pending);
                self.pending.clear();
            }
            self.flush(&mut out)?;
        }
        Ok(out)
    }
    fn flush(&mut self, out: &mut Vec<(i64, i64, String)>) -> Result<(), String> {
        let s = &mut self.segment;
        if s.voiced >= 4 * FRAME {
            let start = s.end - s.audio.len();
            let stream = self.recognizer.create_stream();
            stream.accept_waveform(16000, &s.audio);
            self.recognizer.decode(&stream);
            let result = stream.get_result().ok_or("SenseVoice 转录失败")?;
            let text = result.text.trim();
            if !text.is_empty() {
                out.push((
                    (start / 16) as i64,
                    (s.last_voice.div_ceil(16)) as i64,
                    text.to_owned(),
                ));
            }
        }
        s.audio.clear();
        s.voiced = 0;
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn boundaries() {
        let mut s = Segment::default();
        for _ in 0..1500 {
            assert!(!s.push(&[0.; FRAME]));
        }
        assert_eq!(s.audio.len(), 10 * FRAME);
        for i in 1..=390 {
            assert_eq!(s.push(&[0.1; FRAME]), i == 390);
        }
        s.audio[96000..96000 + WINDOW].fill(0.006);
        let tail = s.split_tail();
        let origin = (1500 - 10) * FRAME;
        assert_eq!(s.end - origin, 96000 + 2 * FRAME);
        assert_eq!(s.end - origin + tail.len(), LIMIT);
        let mut s = Segment::default();
        s.push(&[0.1; FRAME]);
        for i in 1..=30 {
            assert_eq!(s.push(&[0.; FRAME]), i == 30);
        }
    }
    #[test]
    #[ignore = "需要 PERCH_TEST_SENSE_DIR 下的模型和公开 zh.wav"]
    fn public_audio() {
        let dir = std::path::PathBuf::from(std::env::var_os("PERCH_TEST_SENSE_DIR").unwrap());
        let wave = sherpa_onnx::Wave::read(dir.join("zh.wav").to_str().unwrap()).unwrap();
        assert_eq!(wave.sample_rate(), 16000);
        let mut asr = SenseVoice::new(&dir).unwrap();
        let mut out = vec![];
        for chunk in wave.samples().chunks(997) {
            out.extend(asr.feed(chunk, false).unwrap());
        }
        out.extend(asr.feed(&[0.; 16000], false).unwrap());
        assert!(!out.is_empty());
        let first = out.clone();
        out.extend(asr.feed(wave.samples(), true).unwrap());
        println!("{out:?}");
        assert_eq!(out.len(), first.len() * 2);
        assert!(out.windows(2).all(|w| w[0].1 <= w[1].0));
        assert!(asr.feed(&[], true).unwrap().is_empty());
    }

    #[test]
    #[ignore = "需要 PERCH_TEST_SENSE_DIR 下的模型和公开 zh.wav"]
    fn continuous_audio() {
        let dir = std::path::PathBuf::from(std::env::var_os("PERCH_TEST_SENSE_DIR").unwrap());
        let wave = sherpa_onnx::Wave::read(dir.join("zh.wav").to_str().unwrap()).unwrap();
        let mut asr = SenseVoice::new(&dir).unwrap();
        // 去掉首尾长静音，连续播放四遍。
        let audio = wave.samples()[9600..83200].repeat(4);
        let mut out = vec![];
        let mut last = 0;
        for (i, chunk) in audio.chunks(FRAME).enumerate() {
            let now = std::time::Instant::now();
            let segments = asr.feed(chunk, false).unwrap();
            if !segments.is_empty() {
                let ms = (i + 1) * 20;
                println!("输入 {ms}ms，推理 {:?}，{segments:?}", now.elapsed());
                assert!(ms - last <= 8000);
                last = ms;
                out.extend(segments);
            }
        }
        assert!(out.len() >= 2);
        out.extend(asr.feed(&[], true).unwrap());
        println!("全部 {out:?}");
        assert!(out.windows(2).all(|w| w[0].1 <= w[1].0));
        assert_eq!(asr.segment.end, audio.len());
    }
}
