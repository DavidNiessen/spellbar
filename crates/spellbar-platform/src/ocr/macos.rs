//! Text recognition with Vision: `VNRecognizeTextRequest` at the accurate level, with language
//! correction and the languages Vision detects, on the calling thread.

use std::path::Path;

use objc2::AnyThread as _;
use objc2::rc::{Retained, autoreleasepool};
use objc2_foundation::{NSArray, NSData, NSDictionary, NSURL};
use objc2_vision::{
    VNImageRequestHandler, VNRecognizeTextRequest, VNRequest, VNRequestTextRecognitionLevel,
};

use crate::{Error, Result};

pub(super) fn recognize_file(path: &Path) -> Result<String> {
    let url = NSURL::from_file_path(path).ok_or_else(|| Error::Parse {
        path: path.to_path_buf(),
        message: "not a file path".into(),
    })?;
    autoreleasepool(|_| {
        // SAFETY: the options dictionary is empty, so its types do not matter.
        let handler = unsafe {
            VNImageRequestHandler::initWithURL_options(
                VNImageRequestHandler::alloc(),
                &url,
                &NSDictionary::new(),
            )
        };
        perform(&handler)
    })
}

pub(super) fn recognize_png(png: &[u8]) -> Result<String> {
    autoreleasepool(|_| {
        let data = NSData::with_bytes(png);
        let handler = VNImageRequestHandler::initWithData_options(
            VNImageRequestHandler::alloc(),
            &data,
            &NSDictionary::new(),
        );
        perform(&handler)
    })
}

fn perform(handler: &VNImageRequestHandler) -> Result<String> {
    let request = VNRecognizeTextRequest::new();
    request.setRecognitionLevel(VNRequestTextRecognitionLevel::Accurate);
    request.setUsesLanguageCorrection(true);
    request.setAutomaticallyDetectsLanguage(true);
    let generic: Retained<VNRequest> = Retained::into_super(Retained::into_super(request.clone()));
    let requests = NSArray::from_retained_slice(&[generic]);
    handler
        .performRequests_error(&requests)
        .map_err(|error| Error::os("VNRecognizeTextRequest", error.localizedDescription()))?;
    let Some(observations) = request.results() else {
        return Ok(String::new());
    };
    let lines: Vec<String> = observations
        .iter()
        .filter_map(|observation| {
            observation
                .topCandidates(1)
                .firstObject()
                .map(|candidate| candidate.string().to_string())
        })
        .collect();
    Ok(lines.join("\n"))
}
