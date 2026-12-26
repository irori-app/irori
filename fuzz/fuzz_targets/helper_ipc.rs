#![no_main]

use irori_helper_ipc::content_length_rpc::{
    DEFAULT_MAX_FRAME_BYTES, EXT_HOST_MAX_FRAME_BYTES, RpcMessage, RpcRequest, RpcResponse,
    RpcRole, parse_content_length_frame, parse_rpc_message,
};
use irori_helper_ipc::ndjson::{DEFAULT_MAX_LINE_BYTES, parse_ndjson_frame};
use libfuzzer_sys::fuzz_target;

fuzz_target!(|data: &[u8]| {
    let _ = parse_ndjson_frame::<serde_json::Value>(data, DEFAULT_MAX_LINE_BYTES);
    for max_bytes in [DEFAULT_MAX_FRAME_BYTES, EXT_HOST_MAX_FRAME_BYTES] {
        let mut slice = data;
        for _ in 0..8 {
            match parse_content_length_frame(slice, max_bytes) {
                Ok(Some((body, rest))) => {
                    let _ = serde_json::from_slice::<RpcRequest>(body);
                    let _ = serde_json::from_slice::<RpcResponse>(body);
                    if let Ok(msg) = parse_rpc_message(body) {
                        if let RpcMessage::Request(ref req) = msg
                            && let Some(ref id) = req.id
                        {
                            let _ = RpcRole::Host.validate_incoming_request_id(id);
                            let _ = RpcRole::Worker.validate_incoming_request_id(id);
                        }
                        let _ = serde_json::to_vec(&msg);
                    }
                    if rest.len() >= slice.len() {
                        break;
                    }
                    slice = rest;
                }
                Ok(None) | Err(_) => break,
            }
        }
    }
});
