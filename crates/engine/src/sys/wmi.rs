//! WMI queries for the sources without a direct API (02 §1): Defender,
//! Security Center, Device Guard and BitLocker.

use windows::core::{BSTR, PWSTR};
use windows::Win32::System::Com::{
    CoCreateInstance, CoInitializeEx, CoSetProxyBlanket, CoTaskMemFree, CoUninitialize,
    CLSCTX_INPROC_SERVER, COINIT_MULTITHREADED, EOAC_NONE, RPC_C_AUTHN_LEVEL_CALL,
    RPC_C_IMP_LEVEL_IMPERSONATE,
};
use windows::Win32::System::Ole::{SafeArrayGetElement, SafeArrayGetLBound, SafeArrayGetUBound};
use windows::Win32::System::Rpc::{RPC_C_AUTHN_WINNT, RPC_C_AUTHZ_NONE};
use windows::Win32::System::Variant::{
    VariantClear, VariantToBoolean, VariantToStringAlloc, VariantToUInt32, VARENUM, VARIANT,
    VT_ARRAY, VT_EMPTY, VT_I4, VT_NULL, VT_UI4,
};
use windows::Win32::System::Wmi::{
    IEnumWbemClassObject, IWbemClassObject, IWbemLocator, IWbemServices, WbemLocator,
    WBEM_FLAG_FORWARD_ONLY, WBEM_FLAG_RETURN_IMMEDIATELY, WBEM_S_TIMEDOUT,
};

use crate::profile::{failed, ProbeResult};

/// Per-call wait for the next WMI row. A source that hangs longer than this
/// becomes unknown instead of stalling the scan.
const NEXT_TIMEOUT_MS: i32 = 10_000;

/// COM for the current thread for as long as the scope lives. A thread that
/// already runs COM in another apartment keeps it.
pub struct ComScope {
    uninitialize: bool,
}

impl ComScope {
    pub fn enter() -> Self {
        // SAFETY: balanced by CoUninitialize in Drop when this call succeeded.
        let result = unsafe { CoInitializeEx(None, COINIT_MULTITHREADED) };
        Self {
            uninitialize: result.is_ok(),
        }
    }
}

impl Drop for ComScope {
    fn drop(&mut self) {
        if self.uninitialize {
            // SAFETY: matches the successful CoInitializeEx in `enter`.
            unsafe { CoUninitialize() };
        }
    }
}

pub(crate) struct Wmi {
    locator: IWbemLocator,
}

impl Wmi {
    pub(crate) fn new() -> ProbeResult<Self> {
        // SAFETY: plain COM activation of the WMI locator.
        let locator = unsafe { CoCreateInstance(&WbemLocator, None, CLSCTX_INPROC_SERVER)? };
        Ok(Self { locator })
    }

    fn connect(&self, namespace: &str) -> ProbeResult<IWbemServices> {
        let empty = BSTR::new();
        // SAFETY: COM calls on a live locator; the proxy blanket lets WMI
        // impersonate the caller, as WMI requires.
        unsafe {
            let services = self.locator.ConnectServer(
                &BSTR::from(namespace),
                &empty,
                &empty,
                &empty,
                0,
                &empty,
                None,
            )?;
            CoSetProxyBlanket(
                &services,
                RPC_C_AUTHN_WINNT,
                RPC_C_AUTHZ_NONE,
                None,
                RPC_C_AUTHN_LEVEL_CALL,
                RPC_C_IMP_LEVEL_IMPERSONATE,
                None,
                EOAC_NONE,
            )?;
            Ok(services)
        }
    }

    /// Runs a WQL query and returns every row.
    pub(crate) fn query(&self, namespace: &str, wql: &str) -> ProbeResult<Vec<Row>> {
        let services = self.connect(namespace)?;
        // SAFETY: COM calls on live interfaces; each returned row is owned.
        unsafe {
            let rows: IEnumWbemClassObject = services.ExecQuery(
                &BSTR::from("WQL"),
                &BSTR::from(wql),
                WBEM_FLAG_FORWARD_ONLY | WBEM_FLAG_RETURN_IMMEDIATELY,
                None,
            )?;
            let mut found = Vec::new();
            loop {
                let mut slot = [None];
                let mut returned = 0u32;
                let status = rows.Next(NEXT_TIMEOUT_MS, &mut slot, &mut returned);
                if returned == 0 {
                    if status.0 == WBEM_S_TIMEDOUT.0 {
                        return Err(failed("WMI did not answer in time"));
                    }
                    status.ok()?;
                    break;
                }
                if let [Some(row)] = slot {
                    found.push(Row(row));
                }
            }
            Ok(found)
        }
    }
}

pub(crate) struct Row(IWbemClassObject);

struct Variant(VARIANT);

impl Drop for Variant {
    fn drop(&mut self) {
        // SAFETY: the variant was filled by IWbemClassObject::Get.
        let _ = unsafe { VariantClear(&mut self.0) };
    }
}

impl Variant {
    fn is_null(&self) -> bool {
        // SAFETY: reading the discriminant of an initialised VARIANT.
        let kind = unsafe { self.0.Anonymous.Anonymous.vt };
        kind == VT_NULL || kind == VT_EMPTY
    }
}

impl Row {
    fn get(&self, name: &str) -> ProbeResult<Option<Variant>> {
        let name = super::wide(name);
        let mut value = Variant(VARIANT::default());
        // SAFETY: the name is null-terminated; the variant is cleared in Drop.
        unsafe {
            self.0.Get(
                windows::core::PCWSTR(name.as_ptr()),
                0,
                &mut value.0,
                None,
                None,
            )?
        };
        Ok((!value.is_null()).then_some(value))
    }

    pub(crate) fn u32(&self, name: &str) -> ProbeResult<Option<u32>> {
        let Some(value) = self.get(name)? else {
            return Ok(None);
        };
        // SAFETY: converts an initialised variant.
        Ok(Some(unsafe { VariantToUInt32(&value.0)? }))
    }

    pub(crate) fn bool(&self, name: &str) -> ProbeResult<Option<bool>> {
        let Some(value) = self.get(name)? else {
            return Ok(None);
        };
        // SAFETY: converts an initialised variant.
        Ok(Some(unsafe { VariantToBoolean(&value.0)? }.as_bool()))
    }

    pub(crate) fn string(&self, name: &str) -> ProbeResult<Option<String>> {
        let Some(value) = self.get(name)? else {
            return Ok(None);
        };
        // SAFETY: converts an initialised variant; the string is freed with
        // CoTaskMemFree as VariantToStringAlloc requires.
        unsafe {
            let text: PWSTR = VariantToStringAlloc(&value.0)?;
            let result = text.to_string();
            CoTaskMemFree(Some(text.0.cast()));
            result
                .map(Some)
                .map_err(|_| failed("WMI string is not valid UTF-16"))
        }
    }

    pub(crate) fn u32_array(&self, name: &str) -> ProbeResult<Option<Vec<u32>>> {
        let Some(value) = self.get(name)? else {
            return Ok(None);
        };
        // WMI returns uint32[] as a SAFEARRAY of VT_I4, which the propsys
        // array helpers reject; the elements are read one by one.
        // SAFETY: the variant holds a one-dimensional SAFEARRAY of 4-byte
        // integers (checked), read within its bounds.
        unsafe {
            let kind = value.0.Anonymous.Anonymous.vt;
            if kind != VARENUM(VT_ARRAY.0 | VT_I4.0) && kind != VARENUM(VT_ARRAY.0 | VT_UI4.0) {
                return Err(failed("WMI value is not an integer array"));
            }
            let array = value.0.Anonymous.Anonymous.Anonymous.parray;
            if array.is_null() {
                return Ok(Some(Vec::new()));
            }
            let lower = SafeArrayGetLBound(array, 1)?;
            let upper = SafeArrayGetUBound(array, 1)?;
            let mut items = Vec::new();
            for index in lower..=upper {
                let mut item = 0u32;
                SafeArrayGetElement(array, &index, (&raw mut item).cast())?;
                items.push(item);
            }
            Ok(Some(items))
        }
    }
}

impl Row {
    /// The object path of the row, for calling a method on it.
    pub(crate) fn path(&self) -> ProbeResult<Option<String>> {
        self.string("__PATH")
    }
}

impl Wmi {
    /// Calls a method on a class (a static method) or on an object path,
    /// with in-parameters. Returns `ReturnValue` when the method has one.
    pub(crate) fn call(
        &self,
        namespace: &str,
        class: &str,
        path: &str,
        method: &str,
        args: &[(&str, VARIANT)],
    ) -> windows::core::Result<Option<u32>> {
        let services = self.connect(namespace).map_err(|reason| {
            windows::core::Error::new(windows::core::HRESULT(-1), reason.to_string())
        })?;
        let method_name = super::wide(method);
        // SAFETY: COM calls on live interfaces; names are null-terminated and
        // the variants live for the calls.
        unsafe {
            let mut definition = None;
            services.GetObject(
                &BSTR::from(class),
                Default::default(),
                None,
                Some(&mut definition),
                None,
            )?;
            let definition: IWbemClassObject = definition
                .ok_or_else(|| windows::core::Error::new(windows::core::HRESULT(-1), "no class"))?;
            let mut signature = None;
            let mut out_signature = None;
            definition.GetMethod(
                windows::core::PCWSTR(method_name.as_ptr()),
                0,
                &mut signature,
                &mut out_signature,
            )?;
            let input = match signature {
                Some(signature) => {
                    let input = signature.SpawnInstance(0)?;
                    for (name, value) in args {
                        let name = super::wide(name);
                        input.Put(windows::core::PCWSTR(name.as_ptr()), 0, value, 0)?;
                    }
                    Some(input)
                }
                None => None,
            };
            let mut output = None;
            services.ExecMethod(
                &BSTR::from(path),
                &BSTR::from(method),
                Default::default(),
                None,
                input.as_ref(),
                Some(&mut output),
                None,
            )?;
            match output {
                Some(output) => Row(output).u32("ReturnValue").map_err(|reason| {
                    windows::core::Error::new(windows::core::HRESULT(-1), reason.to_string())
                }),
                None => Ok(None),
            }
        }
    }
}
