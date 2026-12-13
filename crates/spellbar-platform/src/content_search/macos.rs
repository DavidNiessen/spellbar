//! The macOS metadata index through `MDQuery`.
//!
//! The query runs asynchronously on the calling thread's run loop, which is run in short
//! slices until the index has gathered its results, so a cancelled search stops the query
//! (`MDQueryStop`) instead of waiting for it. Results are limited with `MDQuerySetMaxCount`
//! and searched in the home folder unless the query names folders.

use std::path::PathBuf;
use std::time::{Duration, Instant};

use objc2_core_foundation::{
    CFArray, CFDate, CFIndex, CFRetained, CFRunLoop, CFRunLoopRunResult, CFString, CFType,
    kCFRunLoopDefaultMode,
};
use objc2_core_services::{MDItem, MDQuery, kMDItemContentModificationDate, kMDItemPath};

use super::macos_query::query_string;
use super::{Availability, Cancel, ContentIndex, ContentMatch, ContentQuery};
use crate::{Error, Result};

/// The longest a query may gather results.
const TIMEOUT: Duration = Duration::from_secs(10);
/// How long the run loop runs between checks for cancellation.
const SLICE: f64 = 0.05;

/// The metadata index.
#[derive(Debug, Default)]
pub(super) struct MetadataIndex;

impl MetadataIndex {
    pub(super) fn new() -> Self {
        Self
    }
}

impl ContentIndex for MetadataIndex {
    fn name(&self) -> &'static str {
        "the macOS metadata index"
    }

    fn availability(&self) -> Availability {
        // The index is part of the system; a volume with indexing turned off just finds
        // nothing there.
        Availability::Available
    }

    fn search(&self, query: &ContentQuery, cancel: &Cancel) -> Result<Vec<ContentMatch>> {
        let Some(text) = query_string(query) else {
            return Ok(Vec::new());
        };
        let string = CFString::from_str(&text);
        // SAFETY: the query string is a valid CFString; no value lists or sorting.
        let md =
            unsafe { MDQuery::new(None, Some(&string), None, None) }.ok_or_else(|| Error::Os {
                api: "MDQueryCreate",
                message: format!("the index did not accept the query {text:?}"),
            })?;
        let folders: Vec<CFRetained<CFString>> = super::default_folders(query)
            .iter()
            .map(|folder| CFString::from_str(&folder.to_string_lossy()))
            .collect();
        let scopes = CFArray::from_retained_objects(&folders);
        let limit = CFIndex::try_from(query.clamped_limit()).unwrap_or(CFIndex::MAX);
        // SAFETY: the scope array holds CFStrings; both calls come before executing.
        unsafe {
            md.set_search_scope(Some(scopes.as_opaque()), 0);
            md.set_max_count(limit);
        }
        // Without `Synchronous` the query gathers on this thread's run loop.
        // SAFETY: the query is new and executed once.
        let started = unsafe { md.execute(0) };
        if !started {
            return Err(Error::Os {
                api: "MDQueryExecute",
                message: "the query did not start".into(),
            });
        }
        let deadline = Instant::now() + TIMEOUT;
        // SAFETY: the query is running; reading its state is allowed on this thread.
        while !unsafe { md.is_gathering_complete() } {
            if cancel.is_cancelled() || Instant::now() > deadline {
                break;
            }
            let result = CFRunLoop::run_in_mode(unsafe { kCFRunLoopDefaultMode }, SLICE, true);
            if result == CFRunLoopRunResult::Finished {
                // No source on the run loop yet; wait a little instead of spinning.
                std::thread::sleep(Duration::from_secs_f64(SLICE));
            }
        }
        // SAFETY: stopping a running or finished query keeps its results.
        unsafe { md.stop() };
        if cancel.is_cancelled() {
            return Ok(Vec::new());
        }
        Ok(results(&md))
    }
}

/// The paths and modification times of the query's results.
fn results(md: &MDQuery) -> Vec<ContentMatch> {
    // SAFETY: the query is stopped, so its result list does not change while it is read.
    let count = unsafe { md.result_count() };
    (0..count)
        .filter_map(|index| {
            // SAFETY: `index` is below the count; results are MDItems owned by the query.
            let item = unsafe { md.result_at_index(index) };
            let item: &MDItem = unsafe { item.cast::<MDItem>().as_ref() }?;
            let path = attribute::<CFString>(item, unsafe { kMDItemPath })?;
            let modified = attribute::<CFDate>(item, unsafe { kMDItemContentModificationDate })
                .and_then(|date| date.to_system_time());
            Some(ContentMatch {
                path: PathBuf::from(path.to_string()),
                modified,
                snippet: None,
                recognized: false,
            })
        })
        .collect()
}

/// An attribute of an item, of type `T`.
fn attribute<T: objc2_core_foundation::ConcreteType>(
    item: &MDItem,
    name: Option<&CFString>,
) -> Option<CFRetained<T>> {
    // SAFETY: `name` is one of the framework's attribute names.
    let value: CFRetained<CFType> = unsafe { item.attribute(name) }?;
    value.downcast::<T>().ok()
}
