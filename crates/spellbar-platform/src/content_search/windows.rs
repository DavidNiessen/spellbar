//! Windows Search through the OLE DB provider of its `SystemIndex` catalog.
//!
//! The provider (`Search.CollatorDSO`) is a COM server of the Windows Search service that any
//! desktop application may use; packaging is not needed. Each search opens a data source, a
//! session and a command, runs the SQL of [`super::windows_sql`] and reads the rows in batches,
//! checking for cancellation between batches. The path is bound by reference (the provider
//! allocates it, the caller frees it) and the modification time as a `FILETIME`.
//!
//! When the Windows Search service is stopped or disabled, creating the data source fails and
//! the index reports itself unavailable.

use std::mem::offset_of;
use std::path::PathBuf;
use std::time::{Duration, SystemTime};

use windows::Win32::Foundation::FILETIME;
use windows::Win32::System::Com::{
    CLSCTX_INPROC_SERVER, COINIT_MULTITHREADED, CoCreateInstance, CoInitializeEx, CoTaskMemFree,
    CoUninitialize,
};
use windows::Win32::System::Search::{
    DB_S_ENDOFROWSET, DBACCESSOR_ROWDATA, DBBINDING, DBMEMOWNER_CLIENTOWNED, DBPARAMIO_NOTPARAM,
    DBPART_LENGTH, DBPART_STATUS, DBPART_VALUE, DBSTATUS_S_OK, DBTYPE_BYREF, DBTYPE_FILETIME,
    DBTYPE_WSTR, HACCESSOR, IAccessor, ICommandText, IDBCreateCommand, IDBCreateSession,
    IDBInitialize, IDataInitialize, IRowset, MSDAINITIALIZE,
};
use windows::core::{GUID, HSTRING, IUnknown, Interface as _};

use super::windows_sql::sql;
use super::{Availability, Cancel, ContentIndex, ContentMatch, ContentQuery};
use crate::{Error, Result};

/// The connection string of the Windows Search provider.
const CONNECTION: &str = "Provider=Search.CollatorDSO;Extended Properties='Application=Windows';";
/// `DBGUID_DEFAULT`: the provider's own SQL dialect.
const DBGUID_DEFAULT: GUID = GUID::from_u128(0xc8b5_21fb_5cf3_11ce_ade5_00aa_0044_773d);
/// Rows fetched at a time.
const BATCH: usize = 32;
/// Seconds between 1601 (`FILETIME`) and 1970.
const FILETIME_TO_UNIX: u64 = 11_644_473_600;

/// One row as the accessor writes it.
#[repr(C)]
struct Row {
    path: *mut u16,
    path_length: usize,
    path_status: u32,
    modified: FILETIME,
    modified_status: u32,
}

/// Windows Search.
#[derive(Debug, Default)]
pub(super) struct WindowsSearch;

impl WindowsSearch {
    pub(super) fn new() -> Self {
        Self
    }
}

impl ContentIndex for WindowsSearch {
    fn name(&self) -> &'static str {
        "Windows Search"
    }

    fn availability(&self) -> Availability {
        match with_com(|| open_session().map(drop)) {
            Ok(()) => Availability::Available,
            Err(error) => {
                log::debug!("Windows Search is not available: {error}");
                Availability::Unavailable(
                    "Windows Search is turned off. Turn on the Windows Search service to search \
                     file contents."
                        .into(),
                )
            }
        }
    }

    fn search(&self, query: &ContentQuery, cancel: &Cancel) -> Result<Vec<ContentMatch>> {
        let Some(sql) = sql(query, &super::default_folders(query)) else {
            return Ok(Vec::new());
        };
        with_com(|| {
            let session = open_session()?;
            if cancel.is_cancelled() {
                return Ok(Vec::new());
            }
            let rowset = execute(&session, &sql)?;
            read_rows(&rowset, query.clamped_limit(), cancel)
        })
    }
}

/// Runs `work` with COM initialized on this thread.
fn with_com<T>(work: impl FnOnce() -> Result<T>) -> Result<T> {
    // SAFETY: balanced by `CoUninitialize` below when it succeeded (also when COM was already
    // initialized, which returns `S_FALSE`).
    let initialized = unsafe { CoInitializeEx(None, COINIT_MULTITHREADED) }.is_ok();
    let result = work();
    if initialized {
        // SAFETY: matches the successful `CoInitializeEx` above.
        unsafe { CoUninitialize() };
    }
    result
}

fn os(api: &'static str, error: &windows::core::Error) -> Error {
    Error::Os {
        api,
        message: error.message(),
    }
}

/// A command factory of a new session with the index.
fn open_session() -> Result<IDBCreateCommand> {
    // SAFETY: plain COM calls with valid arguments; interfaces are released when dropped.
    unsafe {
        let init: IDataInitialize = CoCreateInstance(&MSDAINITIALIZE, None, CLSCTX_INPROC_SERVER)
            .map_err(|error| os("MSDAINITIALIZE", &error))?;
        let mut source: Option<IUnknown> = None;
        init.GetDataSource(
            None,
            CLSCTX_INPROC_SERVER.0,
            &HSTRING::from(CONNECTION),
            &IDBInitialize::IID,
            &raw mut source,
        )
        .map_err(|error| os("IDataInitialize::GetDataSource", &error))?;
        let source: IDBInitialize = source
            .ok_or_else(|| Error::Unsupported("Windows Search".into()))?
            .cast()
            .map_err(|error| os("IDBInitialize", &error))?;
        source
            .Initialize()
            .map_err(|error| os("IDBInitialize::Initialize", &error))?;
        let sessions: IDBCreateSession = source
            .cast()
            .map_err(|error| os("IDBCreateSession", &error))?;
        sessions
            .CreateSession(None, &IDBCreateCommand::IID)
            .and_then(|session| session.cast())
            .map_err(|error| os("IDBCreateSession::CreateSession", &error))
    }
}

/// Runs `sql` and returns its rows.
fn execute(session: &IDBCreateCommand, sql: &str) -> Result<IRowset> {
    // SAFETY: plain COM calls with valid arguments; the text outlives the call.
    unsafe {
        let command: ICommandText = session
            .CreateCommand(None, &ICommandText::IID)
            .and_then(|command| command.cast())
            .map_err(|error| os("IDBCreateCommand::CreateCommand", &error))?;
        command
            .SetCommandText(&DBGUID_DEFAULT, &HSTRING::from(sql))
            .map_err(|error| os("ICommandText::SetCommandText", &error))?;
        let mut rowset: Option<IUnknown> = None;
        command
            .Execute(None, &IRowset::IID, None, None, Some(&raw mut rowset))
            .map_err(|error| os("ICommand::Execute", &error))?;
        rowset
            .ok_or_else(|| Error::Os {
                api: "ICommand::Execute",
                message: "no rows".into(),
            })?
            .cast()
            .map_err(|error| os("IRowset", &error))
    }
}

/// The bindings of [`Row`]: column 1 the path, column 2 the modification time.
fn bindings() -> [DBBINDING; 2] {
    let part = |parts: &[windows::Win32::System::Search::DBPARTENUM]| {
        parts
            .iter()
            .fold(0, |all, part| all | part.0.cast_unsigned())
    };
    [
        DBBINDING {
            iOrdinal: 1,
            obValue: offset_of!(Row, path),
            obLength: offset_of!(Row, path_length),
            obStatus: offset_of!(Row, path_status),
            dwPart: part(&[DBPART_VALUE, DBPART_LENGTH, DBPART_STATUS]),
            dwMemOwner: DBMEMOWNER_CLIENTOWNED.0.cast_unsigned(),
            eParamIO: DBPARAMIO_NOTPARAM.0.cast_unsigned(),
            wType: u16::try_from(DBTYPE_WSTR.0 | DBTYPE_BYREF.0).unwrap_or_default(),
            ..DBBINDING::default()
        },
        DBBINDING {
            iOrdinal: 2,
            obValue: offset_of!(Row, modified),
            obStatus: offset_of!(Row, modified_status),
            dwPart: part(&[DBPART_VALUE, DBPART_STATUS]),
            dwMemOwner: DBMEMOWNER_CLIENTOWNED.0.cast_unsigned(),
            eParamIO: DBPARAMIO_NOTPARAM.0.cast_unsigned(),
            cbMaxLen: size_of::<FILETIME>(),
            wType: u16::try_from(DBTYPE_FILETIME.0).unwrap_or_default(),
            ..DBBINDING::default()
        },
    ]
}

/// Reads at most `limit` rows, stopping early when cancelled.
fn read_rows(rowset: &IRowset, limit: usize, cancel: &Cancel) -> Result<Vec<ContentMatch>> {
    let accessors: IAccessor = rowset.cast().map_err(|error| os("IAccessor", &error))?;
    let bindings = bindings();
    let mut accessor = HACCESSOR::default();
    // SAFETY: the bindings describe `Row`, whose size is the row size.
    unsafe {
        accessors
            .CreateAccessor(
                DBACCESSOR_ROWDATA.0.cast_unsigned(),
                bindings.len(),
                bindings.as_ptr(),
                size_of::<Row>(),
                &raw mut accessor,
                None,
            )
            .map_err(|error| os("IAccessor::CreateAccessor", &error))?;
    }
    let mut matches = Vec::new();
    let mut handles = [0_usize; BATCH];
    while matches.len() < limit && !cancel.is_cancelled() {
        let mut obtained = 0_usize;
        let mut array = handles.as_mut_ptr();
        // SAFETY: `array` points to room for `BATCH` row handles, which the provider fills.
        let result = unsafe {
            (rowset.vtable().GetNextRows)(
                rowset.as_raw(),
                0,
                0,
                isize::try_from(BATCH).unwrap_or(isize::MAX),
                &raw mut obtained,
                &raw mut array,
            )
        };
        if result.is_err() {
            break;
        }
        for &handle in &handles[..obtained.min(BATCH)] {
            if let Some(found) = read_row(rowset, accessor, handle) {
                matches.push(found);
            }
        }
        // SAFETY: releases exactly the handles obtained above.
        unsafe {
            let _ = rowset.ReleaseRows(
                obtained,
                handles.as_ptr(),
                std::ptr::null(),
                std::ptr::null_mut(),
                std::ptr::null_mut(),
            );
        }
        if result == DB_S_ENDOFROWSET || obtained == 0 {
            break;
        }
    }
    // SAFETY: the accessor was created above and is no longer used.
    unsafe {
        let _ = accessors.ReleaseAccessor(accessor, None);
    }
    matches.truncate(limit);
    Ok(matches)
}

/// The match in one row.
fn read_row(rowset: &IRowset, accessor: HACCESSOR, handle: usize) -> Option<ContentMatch> {
    let mut row = Row {
        path: std::ptr::null_mut(),
        path_length: 0,
        path_status: 0,
        modified: FILETIME::default(),
        modified_status: 0,
    };
    // SAFETY: the accessor writes a `Row`.
    unsafe { rowset.GetData(handle, accessor, (&raw mut row).cast()) }.ok()?;
    let path = if row.path.is_null() {
        None
    } else {
        let ok = row.path_status == DBSTATUS_S_OK.0.cast_unsigned();
        // SAFETY: the provider allocated `path_length` bytes of UTF-16 for us to free.
        let text = ok.then(|| unsafe {
            let units = std::slice::from_raw_parts(row.path, row.path_length / 2);
            String::from_utf16_lossy(units)
        });
        unsafe { CoTaskMemFree(Some(row.path.cast_const().cast())) };
        text
    }?;
    let modified = (row.modified_status == DBSTATUS_S_OK.0.cast_unsigned())
        .then(|| filetime(row.modified))
        .flatten();
    Some(ContentMatch {
        path: PathBuf::from(path),
        modified,
        snippet: None,
        recognized: false,
    })
}

/// A `FILETIME` (100 ns since 1601, UTC) as a time.
fn filetime(time: FILETIME) -> Option<SystemTime> {
    let ticks = (u64::from(time.dwHighDateTime) << 32) | u64::from(time.dwLowDateTime);
    let since_1601 = Duration::from_nanos(ticks.checked_mul(100)?);
    let since_1970 = since_1601.checked_sub(Duration::from_secs(FILETIME_TO_UNIX))?;
    SystemTime::UNIX_EPOCH.checked_add(since_1970)
}
