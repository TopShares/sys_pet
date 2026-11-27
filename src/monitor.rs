use std::mem::size_of;
use std::ptr;
use std::time::{Duration, Instant};

use windows_sys::Win32::Foundation::FILETIME;
use windows_sys::Win32::Storage::FileSystem::{
    GetDiskFreeSpaceExW, GetDriveTypeW, GetLogicalDrives,
};
use windows_sys::Win32::System::Performance::{
    PdhAddEnglishCounterW, PdhCloseQuery, PdhCollectQueryData, PdhGetFormattedCounterValue,
    PdhOpenQueryW, PDH_FMT_COUNTERVALUE, PDH_FMT_LARGE, PDH_HCOUNTER, PDH_HQUERY,
};
use windows_sys::Win32::System::SystemInformation::{GlobalMemoryStatusEx, MEMORYSTATUSEX};
use windows_sys::Win32::System::Threading::GetSystemTimes;

/// 当前一轮系统监控数据。
#[derive(Clone, Default)]
pub struct Metrics {
    pub cpu_percent: f32,
    pub memory_percent: f32,
    pub memory_used_gb: f32,
    pub memory_total_gb: f32,
    pub disk_used_percent: f32,
    pub disk_read_mb: f32,
    pub disk_write_mb: f32,
}

/// 负责低频读取 CPU、内存和磁盘状态。
pub struct Monitor {
    last_cpu: Option<(u64, u64, u64)>,
    last_refresh: Instant,
    last_io: Instant,
    last_space: Instant,
    disk_query: Option<DiskQuery>,
}

impl Monitor {
    /// 创建监控器并延迟初始化磁盘性能查询。
    pub fn new() -> Self {
        Self {
            last_cpu: None,
            last_refresh: Instant::now() - Duration::from_secs(2),
            last_io: Instant::now() - Duration::from_secs(2),
            last_space: Instant::now() - Duration::from_secs(20),
            disk_query: None,
        }
    }

    /// 根据三个独立刷新间隔更新监控数据。
    pub fn tick(
        &mut self,
        metrics: &mut Metrics,
        refresh_ms: u32,
        disk_io_ms: u32,
        disk_space_ms: u32,
    ) {
        let now = Instant::now();
        if now.duration_since(self.last_refresh) >= Duration::from_millis(refresh_ms as u64) {
            self.update_cpu_and_memory(metrics);
            self.last_refresh = now;
        }
        if now.duration_since(self.last_io) >= Duration::from_millis(disk_io_ms as u64) {
            self.update_disk_io(metrics);
            self.last_io = now;
        }

        if now.duration_since(self.last_space) >= Duration::from_millis(disk_space_ms as u64) {
            self.update_disk_space(metrics);
            self.last_space = now;
        }
    }

    /// 读取 CPU 利用率和物理内存利用率。
    fn update_cpu_and_memory(&mut self, metrics: &mut Metrics) {
        unsafe {
            let mut idle = FILETIME::default();
            let mut kernel = FILETIME::default();
            let mut user = FILETIME::default();
            if GetSystemTimes(&mut idle, &mut kernel, &mut user) != 0 {
                let idle_now = filetime_value(idle);
                let kernel_now = filetime_value(kernel);
                let user_now = filetime_value(user);
                if let Some((idle_old, kernel_old, user_old)) = self.last_cpu {
                    let idle_delta = idle_now.saturating_sub(idle_old);
                    let total_delta = (kernel_now.saturating_sub(kernel_old))
                        .saturating_add(user_now.saturating_sub(user_old));
                    metrics.cpu_percent = if total_delta == 0 {
                        0.0
                    } else {
                        ((total_delta.saturating_sub(idle_delta) as f64 / total_delta as f64)
                            * 100.0) as f32
                    };
                }
                self.last_cpu = Some((idle_now, kernel_now, user_now));
            }

            let mut memory = MEMORYSTATUSEX {
                dwLength: size_of::<MEMORYSTATUSEX>() as u32,
                ..Default::default()
            };
            if GlobalMemoryStatusEx(&mut memory) != 0 {
                metrics.memory_percent = memory.dwMemoryLoad as f32;
                metrics.memory_total_gb = memory.ullTotalPhys as f32 / 1_073_741_824.0;
                metrics.memory_used_gb =
                    (memory.ullTotalPhys - memory.ullAvailPhys) as f32 / 1_073_741_824.0;
            }
        }
    }

    /// 读取全部逻辑磁盘汇总的读写速率。
    fn update_disk_io(&mut self, metrics: &mut Metrics) {
        if self.disk_query.is_none() {
            self.disk_query = DiskQuery::new();
        }
        if let Some(query) = self.disk_query.as_mut() {
            let (read, write) = query.collect();
            metrics.disk_read_mb = read / 1_048_576.0;
            metrics.disk_write_mb = write / 1_048_576.0;
        }
    }

    /// 汇总所有固定磁盘的容量占用率。
    fn update_disk_space(&mut self, metrics: &mut Metrics) {
        unsafe {
            let mut total_capacity = 0u64;
            let mut total_free = 0u64;
            let drives = GetLogicalDrives();
            for index in 0..26 {
                if drives & (1 << index) == 0 {
                    continue;
                }
                let drive = format!("{}:", (b'A' + index as u8) as char);
                let path = wide(&format!("{}\\", drive));
                if GetDriveTypeW(path.as_ptr()) != 3 {
                    continue;
                }
                let mut free = 0u64;
                let mut total = 0u64;
                let mut available = 0u64;
                if GetDiskFreeSpaceExW(path.as_ptr(), &mut available, &mut total, &mut free) != 0 {
                    total_capacity = total_capacity.saturating_add(total);
                    total_free = total_free.saturating_add(free);
                }
            }
            if total_capacity > 0 {
                metrics.disk_used_percent =
                    ((total_capacity - total_free) as f64 / total_capacity as f64 * 100.0) as f32;
            }
        }
    }
}

/// 将 Windows 文件时间转换为无符号整数。
fn filetime_value(value: FILETIME) -> u64 {
    ((value.dwHighDateTime as u64) << 32) | value.dwLowDateTime as u64
}

/// 持有一组 PDH 磁盘性能计数器。
struct DiskQuery {
    query: PDH_HQUERY,
    read: PDH_HCOUNTER,
    write: PDH_HCOUNTER,
}

impl DiskQuery {
    /// 创建全部逻辑磁盘汇总的读写性能计数器。
    fn new() -> Option<Self> {
        let read_path = r"\LogicalDisk(_Total)\Disk Read Bytes/sec".to_string();
        let write_path = r"\LogicalDisk(_Total)\Disk Write Bytes/sec".to_string();
        let read_wide = wide(&read_path);
        let write_wide = wide(&write_path);
        unsafe {
            let mut query: PDH_HQUERY = ptr::null_mut();
            if PdhOpenQueryW(ptr::null(), 0, &mut query) != 0 {
                return None;
            }
            let mut read: PDH_HCOUNTER = ptr::null_mut();
            let mut write: PDH_HCOUNTER = ptr::null_mut();
            let read_ok = PdhAddEnglishCounterW(query, read_wide.as_ptr(), 0, &mut read) == 0;
            let write_ok = PdhAddEnglishCounterW(query, write_wide.as_ptr(), 0, &mut write) == 0;
            if !read_ok || !write_ok {
                PdhCloseQuery(query);
                return None;
            }
            PdhCollectQueryData(query);
            Some(Self { query, read, write })
        }
    }

    /// 采集一次计数器并返回字节每秒。
    fn collect(&mut self) -> (f32, f32) {
        unsafe {
            if PdhCollectQueryData(self.query) != 0 {
                return (0.0, 0.0);
            }
            (counter_value(self.read), counter_value(self.write))
        }
    }
}

impl Drop for DiskQuery {
    /// 释放 PDH 查询句柄。
    fn drop(&mut self) {
        unsafe {
            PdhCloseQuery(self.query);
        }
    }
}

/// 读取单个 PDH 计数器的数值。
unsafe fn counter_value(counter: PDH_HCOUNTER) -> f32 {
    let mut value_type = 0u32;
    let mut value: PDH_FMT_COUNTERVALUE = std::mem::zeroed();
    if PdhGetFormattedCounterValue(counter, PDH_FMT_LARGE, &mut value_type, &mut value) != 0 {
        return 0.0;
    }
    value.Anonymous.largeValue as f32
}

/// 将 UTF-8 字符串转换为 Windows 宽字符串。
fn wide(value: &str) -> Vec<u16> {
    value.encode_utf16().chain(std::iter::once(0)).collect()
}
