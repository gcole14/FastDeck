use std::ffi::OsString;
use std::io;
use std::mem::{size_of, zeroed};
use std::os::windows::ffi::OsStringExt;
use std::ptr::{null, null_mut};

use windows_sys::Win32::Devices::DeviceAndDriverInstallation::{
    DIGCF_DEVICEINTERFACE, DIGCF_PRESENT, SP_DEVICE_INTERFACE_DATA,
    SP_DEVICE_INTERFACE_DETAIL_DATA_W, SetupDiDestroyDeviceInfoList,
    SetupDiEnumDeviceInterfaces, SetupDiGetClassDevsW, SetupDiGetDeviceInterfaceDetailW,
};
use windows_sys::Win32::Devices::HumanInterfaceDevice::{
    HIDD_ATTRIBUTES, HIDP_CAPS, HidD_FreePreparsedData, HidD_GetAttributes, HidD_GetFeature,
    HidD_GetHidGuid, HidD_GetManufacturerString, HidD_GetPreparsedData, HidD_GetProductString,
    HidD_GetSerialNumberString, HidD_SetFeature, HidP_GetCaps, HIDP_STATUS_SUCCESS,
};
use windows_sys::Win32::Foundation::{
    CloseHandle, ERROR_IO_INCOMPLETE, ERROR_IO_PENDING, GENERIC_READ, GENERIC_WRITE, GetLastError,
    HANDLE, INVALID_HANDLE_VALUE, WAIT_OBJECT_0, WAIT_TIMEOUT,
};
use windows_sys::Win32::Storage::FileSystem::{
    CreateFileW, FILE_FLAG_OVERLAPPED, FILE_SHARE_READ, FILE_SHARE_WRITE, OPEN_EXISTING, ReadFile,
    WriteFile,
};
use windows_sys::Win32::System::IO::{CancelIoEx, GetOverlappedResult, OVERLAPPED};
use windows_sys::Win32::System::Threading::{CreateEventW, ResetEvent, WaitForSingleObject};
use windows_sys::core::GUID;

#[derive(Debug, Clone)]
pub struct HidDeviceInfo {
    pub path: String,
    pub path_wide: Vec<u16>,
    pub vendor_id: u16,
    pub product_id: u16,
    pub version_number: u16,
    pub manufacturer: String,
    pub product: String,
    pub serial_number: String,
    pub usage: u16,
    pub usage_page: u16,
    pub input_report_len: usize,
    pub output_report_len: usize,
    pub feature_report_len: usize,
}

pub struct HidDevice {
    handle: HANDLE,
    read_event: HANDLE,
    write_event: HANDLE,
    pub info: HidDeviceInfo,
}

// Windows HANDLEs are thread-safe to transfer between threads when owned exclusively.
unsafe impl Send for HidDevice {}

impl Drop for HidDevice {
    fn drop(&mut self) {
        unsafe {
            if !self.read_event.is_null() {
                CloseHandle(self.read_event);
            }
            if !self.write_event.is_null() {
                CloseHandle(self.write_event);
            }
            if !self.handle.is_null() && self.handle != INVALID_HANDLE_VALUE {
                CloseHandle(self.handle);
            }
        }
    }
}

fn wide_buf_to_string(buf: &[u16]) -> String {
    let len = buf.iter().position(|&c| c == 0).unwrap_or(buf.len());
    OsString::from_wide(&buf[..len])
        .to_string_lossy()
        .into_owned()
}

pub fn enumerate_hid(filter_vid: Option<u16>) -> io::Result<Vec<HidDeviceInfo>> {
    let mut results = Vec::new();
    unsafe {
        let mut hid_guid: GUID = zeroed();
        HidD_GetHidGuid(&mut hid_guid);

        let dev_info = SetupDiGetClassDevsW(
            &hid_guid,
            null(),
            null_mut(),
            DIGCF_PRESENT | DIGCF_DEVICEINTERFACE,
        );
        if dev_info == INVALID_HANDLE_VALUE as isize {
            return Err(io::Error::last_os_error());
        }

        let mut index: u32 = 0;
        loop {
            let mut iface_data: SP_DEVICE_INTERFACE_DATA = zeroed();
            iface_data.cbSize = size_of::<SP_DEVICE_INTERFACE_DATA>() as u32;

            if SetupDiEnumDeviceInterfaces(dev_info, null(), &hid_guid, index, &mut iface_data) == 0
            {
                break;
            }
            index += 1;

            let mut required_size: u32 = 0;
            SetupDiGetDeviceInterfaceDetailW(
                dev_info,
                &iface_data,
                null_mut(),
                0,
                &mut required_size,
                null_mut(),
            );
            if required_size == 0 {
                continue;
            }

            let mut detail_buf = vec![0u8; required_size as usize];
            let detail = detail_buf.as_mut_ptr() as *mut SP_DEVICE_INTERFACE_DETAIL_DATA_W;
            (*detail).cbSize = size_of::<SP_DEVICE_INTERFACE_DETAIL_DATA_W>() as u32;

            if SetupDiGetDeviceInterfaceDetailW(
                dev_info,
                &iface_data,
                detail,
                required_size,
                null_mut(),
                null_mut(),
            ) == 0
            {
                continue;
            }

            let path_ptr = &(*detail).DevicePath as *const u16;
            let mut path_len = 0usize;
            while *path_ptr.add(path_len) != 0 {
                path_len += 1;
            }
            let mut path_wide = Vec::with_capacity(path_len + 1);
            for i in 0..=path_len {
                path_wide.push(*path_ptr.add(i));
            }
            let path = wide_buf_to_string(&path_wide);

            // Open with 0 access first to query metadata even if another app holds it
            let h = CreateFileW(
                path_wide.as_ptr(),
                0,
                FILE_SHARE_READ | FILE_SHARE_WRITE,
                null(),
                OPEN_EXISTING,
                0,
                null_mut(),
            );
            if h == INVALID_HANDLE_VALUE {
                continue;
            }

            let mut attrs: HIDD_ATTRIBUTES = zeroed();
            attrs.Size = size_of::<HIDD_ATTRIBUTES>() as u32;
            let got_attrs = HidD_GetAttributes(h, &mut attrs) != 0;

            if !got_attrs {
                CloseHandle(h);
                continue;
            }
            if let Some(vid) = filter_vid {
                if attrs.VendorID != vid {
                    CloseHandle(h);
                    continue;
                }
            }

            let mut str_buf = [0u16; 256];
            let manufacturer = if HidD_GetManufacturerString(
                h,
                str_buf.as_mut_ptr() as *mut _,
                (str_buf.len() * 2) as u32,
            ) != 0
            {
                wide_buf_to_string(&str_buf)
            } else {
                String::new()
            };

            str_buf.fill(0);
            let product = if HidD_GetProductString(
                h,
                str_buf.as_mut_ptr() as *mut _,
                (str_buf.len() * 2) as u32,
            ) != 0
            {
                wide_buf_to_string(&str_buf)
            } else {
                String::new()
            };

            str_buf.fill(0);
            let serial_number = if HidD_GetSerialNumberString(
                h,
                str_buf.as_mut_ptr() as *mut _,
                (str_buf.len() * 2) as u32,
            ) != 0
            {
                wide_buf_to_string(&str_buf)
            } else {
                String::new()
            };

            let mut caps: HIDP_CAPS = zeroed();
            let mut preparsed = 0isize;
            if HidD_GetPreparsedData(h, &mut preparsed) != 0 {
                let _ = HidP_GetCaps(preparsed, &mut caps) == HIDP_STATUS_SUCCESS;
                HidD_FreePreparsedData(preparsed);
            }

            CloseHandle(h);

            results.push(HidDeviceInfo {
                path,
                path_wide,
                vendor_id: attrs.VendorID,
                product_id: attrs.ProductID,
                version_number: attrs.VersionNumber,
                manufacturer,
                product,
                serial_number,
                usage: caps.Usage,
                usage_page: caps.UsagePage,
                input_report_len: caps.InputReportByteLength as usize,
                output_report_len: caps.OutputReportByteLength as usize,
                feature_report_len: caps.FeatureReportByteLength as usize,
            });
        }

        SetupDiDestroyDeviceInfoList(dev_info);
    }

    Ok(results)
}

impl HidDevice {
    pub fn open(info: HidDeviceInfo) -> io::Result<Self> {
        unsafe {
            let handle = CreateFileW(
                info.path_wide.as_ptr(),
                GENERIC_READ | GENERIC_WRITE,
                FILE_SHARE_READ | FILE_SHARE_WRITE,
                null(),
                OPEN_EXISTING,
                FILE_FLAG_OVERLAPPED,
                null_mut(),
            );
            if handle == INVALID_HANDLE_VALUE {
                return Err(io::Error::last_os_error());
            }

            let read_event = CreateEventW(null(), 1, 0, null());
            let write_event = CreateEventW(null(), 1, 0, null());
            if read_event.is_null() || write_event.is_null() {
                if !read_event.is_null() {
                    CloseHandle(read_event);
                }
                if !write_event.is_null() {
                    CloseHandle(write_event);
                }
                CloseHandle(handle);
                return Err(io::Error::last_os_error());
            }

            Ok(Self {
                handle,
                read_event,
                write_event,
                info,
            })
        }
    }

    pub fn get_feature_report(&self, report_id: u8) -> io::Result<Vec<u8>> {
        let len = self.info.feature_report_len.max(32);
        let mut buf = vec![0u8; len];
        buf[0] = report_id;
        let ok = unsafe {
            HidD_GetFeature(self.handle, buf.as_mut_ptr() as *mut _, buf.len() as u32)
        };
        if ok == 0 {
            Err(io::Error::last_os_error())
        } else {
            Ok(buf)
        }
    }

    pub fn send_feature_report(&self, data: &[u8]) -> io::Result<()> {
        let len = self.info.feature_report_len.max(data.len());
        let mut buf = vec![0u8; len];
        let copy_len = data.len().min(len);
        buf[..copy_len].copy_from_slice(&data[..copy_len]);
        let ok = unsafe {
            HidD_SetFeature(self.handle, buf.as_ptr() as *const _, buf.len() as u32)
        };
        if ok == 0 {
            Err(io::Error::last_os_error())
        } else {
            Ok(())
        }
    }

    pub fn write_report(&self, data: &[u8]) -> io::Result<usize> {
        let len = self.info.output_report_len.max(data.len());
        let mut buf = vec![0u8; len];
        let copy_len = data.len().min(len);
        buf[..copy_len].copy_from_slice(&data[..copy_len]);

        unsafe {
            ResetEvent(self.write_event);
            let mut ov: OVERLAPPED = zeroed();
            ov.hEvent = self.write_event;

            let mut written: u32 = 0;
            let ok = WriteFile(
                self.handle,
                buf.as_ptr(),
                buf.len() as u32,
                &mut written,
                &mut ov,
            );
            if ok == 0 {
                let err = GetLastError();
                if err != ERROR_IO_PENDING {
                    return Err(io::Error::from_raw_os_error(err as i32));
                }
                let wait = WaitForSingleObject(self.write_event, 2000);
                if wait != WAIT_OBJECT_0 {
                    CancelIoEx(self.handle, &ov);
                    return Err(io::Error::new(io::ErrorKind::TimedOut, "HID write timed out"));
                }
                if GetOverlappedResult(self.handle, &ov, &mut written, 1) == 0 {
                    return Err(io::Error::last_os_error());
                }
            }
            Ok(written as usize)
        }
    }

    /// Reads one input report with a timeout in milliseconds. Returns `Ok(None)` on timeout.
    pub fn read_report_timeout(&self, timeout_ms: u32) -> io::Result<Option<Vec<u8>>> {
        let len = self.info.input_report_len.max(64);
        let mut buf = vec![0u8; len];

        unsafe {
            ResetEvent(self.read_event);
            let mut ov: OVERLAPPED = zeroed();
            ov.hEvent = self.read_event;

            let mut bytes_read: u32 = 0;
            let ok = ReadFile(
                self.handle,
                buf.as_mut_ptr(),
                buf.len() as u32,
                &mut bytes_read,
                &mut ov,
            );
            if ok != 0 {
                buf.truncate(bytes_read as usize);
                return Ok(Some(buf));
            }

            let err = GetLastError();
            if err != ERROR_IO_PENDING {
                return Err(io::Error::from_raw_os_error(err as i32));
            }

            let wait = WaitForSingleObject(self.read_event, timeout_ms);
            if wait == WAIT_TIMEOUT {
                CancelIoEx(self.handle, &ov);
                // Ensure the cancelled I/O completes before `ov` and `buf` are dropped!
                let mut dummy: u32 = 0;
                let _ = GetOverlappedResult(self.handle, &ov, &mut dummy, 1);
                return Ok(None);
            }
            if wait != WAIT_OBJECT_0 {
                CancelIoEx(self.handle, &ov);
                let mut dummy: u32 = 0;
                let _ = GetOverlappedResult(self.handle, &ov, &mut dummy, 1);
                return Err(io::Error::last_os_error());
            }

            if GetOverlappedResult(self.handle, &ov, &mut bytes_read, 1) == 0 {
                let err2 = GetLastError();
                if err2 == ERROR_IO_INCOMPLETE {
                    return Ok(None);
                }
                return Err(io::Error::from_raw_os_error(err2 as i32));
            }

            buf.truncate(bytes_read as usize);
            Ok(Some(buf))
        }
    }
}
