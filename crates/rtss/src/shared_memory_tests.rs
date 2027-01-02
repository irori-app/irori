use super::*;

#[test]
fn shared_memory_structs_match_rtss_v2_abi() {
    assert_eq!(std::mem::size_of::<RtssSharedMemoryHeader>(), 36);
    assert_eq!(std::mem::size_of::<RtssEmbeddedObjectGraph>(), 36);
    assert_eq!(std::mem::offset_of!(RtssEmbeddedObjectGraph, dw_flags), 20);
    assert_eq!(std::mem::offset_of!(RtssEmbeddedObjectGraph, flt_min), 24);
    assert_eq!(std::mem::offset_of!(RtssEmbeddedObjectGraph, flt_max), 28);
    assert_eq!(
        std::mem::offset_of!(RtssEmbeddedObjectGraph, dw_data_count),
        32
    );
    assert_eq!(
        std::mem::size_of::<RtssOsdEntry>(),
        256 + 256 + 4096 + 262_144
    );
    assert_eq!(encode_rtss_ansi("48°C · ok"), b"48\xB0C \xB7 ok");
    assert_eq!(decode_rtss_api_label(0x0007), "D3D11");
    assert_eq!(decode_rtss_api_label(0x0008), "D3D12");
    assert_eq!(decode_rtss_api_label(0x000A), "Vulkan");
    assert_eq!(decode_rtss_api_label(0x0001), "OGL");
}
