#![no_main]

use irori_helper_ipc::content_length_rpc::{
    DEFAULT_MAX_FRAME_BYTES, RpcRequest, RpcResponse, parse_content_length_frame,
};
use irori_helper_ipc::ndjson::{DEFAULT_MAX_LINE_BYTES, parse_ndjson_frame};
use libfuzzer_sys::fuzz_target;

fuzz_target!(|data: &[u8]| {
    let _ = parse_ndjson_frame::<serde_json::Value>(data, DEFAULT_MAX_LINE_BYTES);
    let mut slice = data;
    for _ in 0..8 {
        match parse_content_length_frame(slice, DEFAULT_MAX_FRAME_BYTES) {
            Ok(Some((body, rest))) => {
                let _ = serde_json::from_slice::<RpcRequest>(body);
                let _ = serde_json::from_slice::<RpcResponse>(body);
                if rest.len() >= slice.len() {
                    break;
                }
                slice = rest;
            }
            Ok(None) | Err(_) => break,
        }
    }
});
