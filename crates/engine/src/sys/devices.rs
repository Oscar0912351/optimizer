//! Device enumeration through SetupAPI, read-only.

use windows::core::{Owned, GUID, PCWSTR};
use windows::Win32::Devices::DeviceAndDriverInstallation::{
    SetupDiEnumDeviceInfo, SetupDiEnumDeviceInterfaces, SetupDiGetClassDevsW,
    SetupDiGetDeviceInterfaceDetailW, SetupDiGetDevicePropertyW, DIGCF_DEVICEINTERFACE,
    DIGCF_PRESENT, HDEVINFO, SP_DEVICE_INTERFACE_DATA, SP_DEVICE_INTERFACE_DETAIL_DATA_W,
    SP_DEVINFO_DATA,
};
use windows::Win32::Devices::Properties::DEVPROPTYPE;
use windows::Win32::Foundation::{DEVPROPKEY, ERROR_NO_MORE_ITEMS, FILETIME};

use crate::profile::ProbeResult;

pub(crate) struct DeviceSet {
    set: Owned<HDEVINFO>,
}

pub(crate) struct Device<'a> {
    set: &'a DeviceSet,
    data: SP_DEVINFO_DATA,
}

impl DeviceSet {
    /// Present devices of one setup class.
    pub(crate) fn class(class: &GUID) -> ProbeResult<Self> {
        // SAFETY: the returned set is owned and destroyed by `Owned`.
        let set =
            unsafe { SetupDiGetClassDevsW(Some(class), PCWSTR::null(), None, DIGCF_PRESENT)? };
        Ok(Self {
            set: unsafe { Owned::new(set) },
        })
    }

    /// Present device interfaces of one interface class.
    pub(crate) fn interfaces(class: &GUID) -> ProbeResult<Self> {
        // SAFETY: as above.
        let set = unsafe {
            SetupDiGetClassDevsW(
                Some(class),
                PCWSTR::null(),
                None,
                DIGCF_PRESENT | DIGCF_DEVICEINTERFACE,
            )?
        };
        Ok(Self {
            set: unsafe { Owned::new(set) },
        })
    }

    pub(crate) fn devices(&self) -> ProbeResult<Vec<Device<'_>>> {
        let mut devices = Vec::new();
        for index in 0.. {
            let mut data = SP_DEVINFO_DATA {
                cbSize: size_of::<SP_DEVINFO_DATA>() as u32,
                ..Default::default()
            };
            // SAFETY: `data` is sized as SetupAPI requires.
            match unsafe { SetupDiEnumDeviceInfo(*self.set, index, &mut data) } {
                Ok(()) => devices.push(Device { set: self, data }),
                Err(error) if error.code() == ERROR_NO_MORE_ITEMS.to_hresult() => break,
                Err(error) => return Err(error.into()),
            }
        }
        Ok(devices)
    }

    /// Device paths of every interface in the set, for `CreateFileW`.
    pub(crate) fn interface_paths(&self, class: &GUID) -> ProbeResult<Vec<Vec<u16>>> {
        let mut paths = Vec::new();
        for index in 0.. {
            let mut interface = SP_DEVICE_INTERFACE_DATA {
                cbSize: size_of::<SP_DEVICE_INTERFACE_DATA>() as u32,
                ..Default::default()
            };
            // SAFETY: `interface` is sized as SetupAPI requires.
            match unsafe {
                SetupDiEnumDeviceInterfaces(*self.set, None, class, index, &mut interface)
            } {
                Ok(()) => {}
                Err(error) if error.code() == ERROR_NO_MORE_ITEMS.to_hresult() => break,
                Err(error) => return Err(error.into()),
            }
            let mut needed = 0u32;
            // SAFETY: the first call reports the size; the second fills an
            // aligned buffer of that size whose cbSize is the fixed header size.
            unsafe {
                let _ = SetupDiGetDeviceInterfaceDetailW(
                    *self.set,
                    &interface,
                    None,
                    0,
                    Some(&mut needed),
                    None,
                );
                let mut buffer = vec![0u64; (needed as usize).div_ceil(8)];
                let detail = buffer
                    .as_mut_ptr()
                    .cast::<SP_DEVICE_INTERFACE_DETAIL_DATA_W>();
                (*detail).cbSize = size_of::<SP_DEVICE_INTERFACE_DETAIL_DATA_W>() as u32;
                SetupDiGetDeviceInterfaceDetailW(
                    *self.set,
                    &interface,
                    Some(detail),
                    needed,
                    None,
                    None,
                )?;
                let start = std::mem::offset_of!(SP_DEVICE_INTERFACE_DETAIL_DATA_W, DevicePath) / 2;
                let units =
                    std::slice::from_raw_parts(buffer.as_ptr().cast::<u16>(), needed as usize / 2);
                let mut path: Vec<u16> = units[start..]
                    .iter()
                    .copied()
                    .take_while(|&c| c != 0)
                    .collect();
                path.push(0);
                paths.push(path);
            }
        }
        Ok(paths)
    }
}

impl Device<'_> {
    fn property(&self, key: &DEVPROPKEY) -> ProbeResult<Option<Vec<u8>>> {
        let mut kind = DEVPROPTYPE::default();
        let mut needed = 0u32;
        // SAFETY: the first call reports the size; the second fills a buffer
        // of that size.
        unsafe {
            let _ = SetupDiGetDevicePropertyW(
                *self.set.set,
                &self.data,
                key,
                &mut kind,
                None,
                Some(&mut needed),
                0,
            );
            if needed == 0 {
                return Ok(None);
            }
            let mut buffer = vec![0u8; needed as usize];
            SetupDiGetDevicePropertyW(
                *self.set.set,
                &self.data,
                key,
                &mut kind,
                Some(&mut buffer),
                None,
                0,
            )?;
            Ok(Some(buffer))
        }
    }

    /// A string-list property, such as the hardware IDs.
    pub(crate) fn strings(&self, key: &DEVPROPKEY) -> ProbeResult<Vec<String>> {
        let Some(bytes) = self.property(key)? else {
            return Ok(Vec::new());
        };
        let units = super::utf16_units(&bytes);
        Ok(units
            .split(|&c| c == 0)
            .filter(|s| !s.is_empty())
            .map(String::from_utf16_lossy)
            .collect())
    }

    pub(crate) fn filetime(&self, key: &DEVPROPKEY) -> ProbeResult<Option<FILETIME>> {
        let Some(bytes) = self.property(key)? else {
            return Ok(None);
        };
        let Some(raw) = bytes.get(..8) else {
            return Ok(None);
        };
        let value = u64::from_le_bytes([
            raw[0], raw[1], raw[2], raw[3], raw[4], raw[5], raw[6], raw[7],
        ]);
        Ok(Some(FILETIME {
            dwLowDateTime: value as u32,
            dwHighDateTime: (value >> 32) as u32,
        }))
    }
}

/// A FILETIME as a calendar date, `YYYY-MM-DD` in UTC.
pub(crate) fn filetime_date(time: FILETIME) -> Option<String> {
    let ticks = (u64::from(time.dwHighDateTime) << 32) | u64::from(time.dwLowDateTime);
    let unix = (ticks / 10_000_000) as i64 - 11_644_473_600;
    time::OffsetDateTime::from_unix_timestamp(unix)
        .ok()
        .map(|t| t.date().to_string())
}

impl Device<'_> {
    /// The driver's key under its setup class, for example
    /// `{4d36e972-e325-11ce-bfc1-08002be10318}` followed by `0001`.
    pub(crate) fn driver_key(&self) -> ProbeResult<Option<String>> {
        use windows::Win32::Devices::DeviceAndDriverInstallation::{
            SetupDiGetDeviceRegistryPropertyW, SPDRP_DRIVER,
        };
        let mut buffer = [0u8; 512];
        let mut needed = 0u32;
        // SAFETY: the buffer and its size are passed together.
        let result = unsafe {
            SetupDiGetDeviceRegistryPropertyW(
                *self.set.set,
                &self.data,
                SPDRP_DRIVER,
                None,
                Some(&mut buffer),
                Some(&mut needed),
            )
        };
        match result {
            Ok(()) => {
                let used = (needed as usize).min(buffer.len());
                Ok(super::clean(&super::from_wide(&super::utf16_units(
                    &buffer[..used],
                ))))
            }
            Err(error)
                if error.code() == windows::Win32::Foundation::ERROR_INVALID_DATA.to_hresult() =>
            {
                Ok(None)
            }
            Err(error) => Err(error.into()),
        }
    }

    /// Restarts the device so its driver reads changed settings (05 §9:
    /// a network adapter drops for a few seconds).
    pub(crate) fn restart(&self) -> windows::core::Result<()> {
        use windows::Win32::Devices::DeviceAndDriverInstallation::{
            SetupDiCallClassInstaller, SetupDiSetClassInstallParamsW, DICS_FLAG_GLOBAL,
            DICS_PROPCHANGE, DIF_PROPERTYCHANGE, SP_CLASSINSTALL_HEADER, SP_PROPCHANGE_PARAMS,
        };
        let params = SP_PROPCHANGE_PARAMS {
            ClassInstallHeader: SP_CLASSINSTALL_HEADER {
                cbSize: size_of::<SP_CLASSINSTALL_HEADER>() as u32,
                InstallFunction: DIF_PROPERTYCHANGE,
            },
            StateChange: DICS_PROPCHANGE,
            Scope: DICS_FLAG_GLOBAL,
            HwProfile: 0,
        };
        // SAFETY: the parameters start with their header, as SetupAPI
        // requires, and live for both calls.
        unsafe {
            SetupDiSetClassInstallParamsW(
                *self.set.set,
                Some(&self.data),
                Some(&params.ClassInstallHeader),
                size_of::<SP_PROPCHANGE_PARAMS>() as u32,
            )?;
            SetupDiCallClassInstaller(DIF_PROPERTYCHANGE, *self.set.set, Some(&self.data))
        }
    }
}
