use crate::model::Behavior;
use std::{
    collections::HashMap,
    sync::{
        Arc, Mutex, Weak,
        atomic::{AtomicU8, Ordering},
        mpsc,
    },
    time::Duration,
};
use windows::{
    Win32::{Graphics::Dxgi::*, System::Performance::*},
    core::{PCWSTR, w},
};

struct Counters {
    query: PDH_HQUERY,
    load: PDH_HCOUNTER,
    memory: PDH_HCOUNTER,
    luid: String,
    capacity: f64,
    buf: Vec<u64>,
}
impl Drop for Counters {
    fn drop(&mut self) {
        unsafe {
            PdhCloseQuery(self.query);
        }
    }
}
impl Counters {
    fn new() -> Option<Self> {
        unsafe {
            let factory: IDXGIFactory1 = CreateDXGIFactory1().ok()?;
            let adapter = factory.EnumAdapters1(0).ok()?.GetDesc1().ok()?;
            let id = adapter.AdapterLuid;
            let mut query = PDH_HQUERY::default();
            if PdhOpenQueryW(PCWSTR::null(), 0, &mut query) != 0 {
                return None;
            }
            let mut c = Self {
                query,
                load: Default::default(),
                memory: Default::default(),
                luid: format!("luid_0x{:08x}_0x{:08x}_", id.HighPart, id.LowPart),
                capacity: adapter.DedicatedVideoMemory as f64,
                buf: vec![],
            };
            PdhAddEnglishCounterW(
                query,
                w!(r"\GPU Engine(*)\Utilization Percentage"),
                0,
                &mut c.load,
            );
            PdhAddEnglishCounterW(
                query,
                w!(r"\GPU Adapter Memory(*)\Dedicated Usage"),
                0,
                &mut c.memory,
            );
            if c.load.is_invalid() && c.memory.is_invalid() {
                return None;
            }
            PdhCollectQueryData(query);
            Some(c)
        }
    }
    fn values(&mut self, handle: PDH_HCOUNTER, mut add: impl FnMut(&str, f64)) {
        if handle.is_invalid() {
            return;
        }
        let (mut bytes, mut count) = (0, 0);
        unsafe {
            if PdhGetFormattedCounterArrayW(handle, PDH_FMT_DOUBLE, &mut bytes, &mut count, None)
                != PDH_MORE_DATA
                || bytes > 8 << 20
                || bytes == 0
            {
                return;
            }
            self.buf.resize((bytes as usize).div_ceil(8), 0);
            let ptr = self.buf.as_mut_ptr().cast::<PDH_FMT_COUNTERVALUE_ITEM_W>();
            if PdhGetFormattedCounterArrayW(
                handle,
                PDH_FMT_DOUBLE,
                &mut bytes,
                &mut count,
                Some(ptr),
            ) != 0
            {
                return;
            }
            for entry in std::slice::from_raw_parts(ptr, count as usize) {
                if entry.FmtValue.CStatus > 1 || entry.szName.is_null() {
                    continue;
                }
                let v = entry.FmtValue.Anonymous.doubleValue;
                if !v.is_finite() || v < 0. {
                    continue;
                }
                if let Ok(name) = entry.szName.to_string()
                    && name.to_ascii_lowercase().contains(&self.luid)
                {
                    add(&name, v);
                }
            }
        }
    }
    fn read(&mut self) -> (f64, f64) {
        if unsafe { PdhCollectQueryData(self.query) } != 0 {
            return (0., 0.);
        }
        let own = format!("pid_{}_", std::process::id());
        let mut engines = HashMap::<String, f64>::new();
        self.values(self.load, |name, v| {
            if !name.starts_with(&own)
                && let Some((_, key)) = name.split_once("_phys_")
            {
                *engines.entry(key.into()).or_default() += v;
            }
        });
        let mut used = 0f64;
        self.values(self.memory, |_, v| used = used.max(v));
        (
            engines.into_values().fold(0., f64::max),
            if self.capacity >= 512. * 1048576. {
                100. * used / self.capacity
            } else {
                0.
            },
        )
    }
}
#[derive(Default)]
struct Gate {
    hot: u8,
    cool: u8,
    level: u8,
}
impl Gate {
    fn sample(&mut self, gpu: f64, mem: f64) -> u8 {
        if mem >= 94. {
            self.level = 2;
            self.hot = 0;
            self.cool = 0;
        } else if gpu >= 85. || mem >= 86. {
            self.hot = self.hot.saturating_add(1);
            self.cool = 0;
            if self.hot >= 2 {
                self.level = self.level.max(1);
            }
        } else {
            self.hot = 0;
            if gpu < 70. && mem < 80. {
                self.cool = self.cool.saturating_add(1);
                if self.cool >= 5 {
                    self.level = 0;
                }
            } else {
                self.cool = 0;
            }
        }
        self.level
    }
}
pub struct Watch {
    _stop: mpsc::Sender<()>,
    level: Arc<AtomicU8>,
}
impl Watch {
    pub fn shared() -> Arc<Self> {
        static WATCH: Mutex<Weak<Watch>> = Mutex::new(Weak::new());
        let mut slot = WATCH.lock().unwrap();
        if let Some(watch) = slot.upgrade() {
            return watch;
        }
        let watch = Arc::new(Self::spawn());
        *slot = Arc::downgrade(&watch);
        watch
    }
    fn spawn() -> Self {
        let (tx, rx) = mpsc::channel();
        let level = Arc::new(AtomicU8::new(0));
        let state = level.clone();
        std::thread::spawn(move || {
            let Some(mut stats) = Counters::new() else {
                return;
            };
            let mut gate = Gate::default();
            while rx.recv_timeout(Duration::from_secs(1)) == Err(mpsc::RecvTimeoutError::Timeout) {
                let (gpu, mem) = stats.read();
                state.store(gate.sample(gpu, mem), Ordering::Relaxed);
            }
        });
        Self { _stop: tx, level }
    }
    pub fn mode(&self, policy: usize) -> Behavior {
        match (self.level.load(Ordering::Relaxed), policy) {
            (0, _) | (_, 0) => Behavior::Continue,
            (_, 1) | (1, 2) => Behavior::Pause,
            _ => Behavior::Unload,
        }
    }
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn thresholds() {
        let mut g = Gate::default();
        for (gpu, mem, level) in [
            (99., 50., 0),
            (50., 50., 0),
            (86., 70., 0),
            (90., 80., 1),
            (20., 94., 2),
            (75., 81., 2),
        ] {
            assert_eq!(g.sample(gpu, mem), level);
        }
        for _ in 0..4 {
            assert_eq!(g.sample(20., 40.), 2)
        }
        assert_eq!(g.sample(20., 40.), 0);
    }
    #[test]
    #[ignore = "requires GPU performance counters"]
    fn counters() {
        let mut s = Counters::new().unwrap();
        std::thread::sleep(Duration::from_secs(1));
        let (gpu, mem) = s.read();
        println!("GPU {gpu:.2}% VRAM {mem:.2}%");
        assert!(gpu > 0. || mem > 0.);
    }
}
