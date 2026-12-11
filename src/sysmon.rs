use std::mem::{size_of, zeroed};

use windows_sys::Win32::Foundation::FILETIME;
use windows_sys::Win32::System::ProcessStatus::{GetProcessMemoryInfo, PROCESS_MEMORY_COUNTERS};
use windows_sys::Win32::System::SystemInformation::{
    GetLocalTime, GlobalMemoryStatusEx, MEMORYSTATUSEX,
};
use windows_sys::Win32::System::Threading::{GetCurrentProcess, GetSystemTimes};

pub struct SysMonitor {
    prev_idle: u64,
    prev_kernel: u64,
    prev_user: u64,
    pub cpu_pct: f32,
    pub cpu_history: Vec<f32>,
    pub ram_pct: f32,
    pub ram_used_gb: f32,
    pub ram_total_gb: f32,
    pub ram_history: Vec<f32>,
}

impl SysMonitor {
    pub fn new() -> Self {
        let mut s = Self {
            prev_idle: 0,
            prev_kernel: 0,
            prev_user: 0,
            cpu_pct: 0.0,
            cpu_history: vec![0.0; 24],
            ram_pct: 0.0,
            ram_used_gb: 0.0,
            ram_total_gb: 0.0,
            ram_history: vec![0.0; 24],
        };
        s.sample();
        s
    }

    pub fn sample(&mut self) {
        // CPU usage via GetSystemTimes
        unsafe {
            let mut idle: FILETIME = zeroed();
            let mut kernel: FILETIME = zeroed();
            let mut user: FILETIME = zeroed();
            if GetSystemTimes(&mut idle, &mut kernel, &mut user) != 0 {
                let i = ft_to_u64(idle);
                let k = ft_to_u64(kernel);
                let u = ft_to_u64(user);

                if self.prev_kernel != 0 {
                    let di = i.saturating_sub(self.prev_idle);
                    let dk = k.saturating_sub(self.prev_kernel);
                    let du = u.saturating_sub(self.prev_user);
                    let total = dk.saturating_add(du);
                    if total > 0 {
                        let busy = total.saturating_sub(di);
                        self.cpu_pct = ((busy as f64 / total as f64) * 100.0) as f32;
                    }
                }
                self.prev_idle = i;
                self.prev_kernel = k;
                self.prev_user = u;
            }

            let mut mem: MEMORYSTATUSEX = zeroed();
            mem.dwLength = size_of::<MEMORYSTATUSEX>() as u32;
            if GlobalMemoryStatusEx(&mut mem) != 0 {
                self.ram_pct = mem.dwMemoryLoad as f32;
                let total = mem.ullTotalPhys as f64;
                let avail = mem.ullAvailPhys as f64;
                self.ram_total_gb = (total / (1024.0 * 1024.0 * 1024.0)) as f32;
                self.ram_used_gb = ((total - avail) / (1024.0 * 1024.0 * 1024.0)) as f32;
            }
        }

        if self.cpu_history.len() >= 24 {
            self.cpu_history.remove(0);
        }
        self.cpu_history.push(self.cpu_pct);

        if self.ram_history.len() >= 24 {
            self.ram_history.remove(0);
        }
        self.ram_history.push(self.ram_pct);
    }
}

pub fn local_clock_strings() -> (String, String) {
    unsafe {
        let mut st = zeroed();
        GetLocalTime(&mut st);
        let time_str = format!("{:02}:{:02}", st.wHour, st.wMinute);
        let dow = match st.wDayOfWeek {
            0 => "SUN",
            1 => "MON",
            2 => "TUE",
            3 => "WED",
            4 => "THU",
            5 => "FRI",
            6 => "SAT",
            _ => "",
        };
        let sub_str = format!("{} {:02}/{:02}", dow, st.wMonth, st.wDay);
        (time_str, sub_str)
    }
}

pub fn current_process_working_set_mb() -> f64 {
    unsafe {
        let mut pmc: PROCESS_MEMORY_COUNTERS = zeroed();
        pmc.cb = size_of::<PROCESS_MEMORY_COUNTERS>() as u32;
        if GetProcessMemoryInfo(GetCurrentProcess(), &mut pmc, pmc.cb) != 0 {
            pmc.WorkingSetSize as f64 / (1024.0 * 1024.0)
        } else {
            0.0
        }
    }
}

fn ft_to_u64(ft: FILETIME) -> u64 {
    ((ft.dwHighDateTime as u64) << 32) | (ft.dwLowDateTime as u64)
}
