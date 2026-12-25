use std::net::{Ipv4Addr, SocketAddr, SocketAddrV4, UdpSocket};
use std::time::{Duration, Instant};

use super::DsuServer;
use super::imu_linux::{
    DEFAULT_ACCEL_RESOLUTION, DEFAULT_GYRO_RESOLUTION, event_node_index, has_gyro_axes,
    scale_accel_g, scale_gyro_dps, synthetic_mac,
};
use super::protocol::{
    BatteryStatus, CLIENT_MAGIC, ClientRequest, ConnectionType, DeviceModel, HEADER_LEN, ImuSample,
    MSG_TYPE_PAD_DATA, MSG_TYPE_PORT_INFO, MSG_TYPE_VERSION, PROTOCOL_VERSION, SERVER_MAGIC,
    SUBSCRIPTION_TTL, SlotInfo, SlotState, SubscriptionTracker, crc32, decode_request,
    encode_client_request, encode_pad_data_response, encode_port_info_response,
    encode_version_response,
};

#[test]
fn crc32_matches_ieee_802_3_standard_vector() {
    assert_eq!(crc32(b"123456789"), 0xCBF4_3926);
    assert_eq!(crc32(b""), 0x0000_0000);
}

#[test]
fn protocol_encodes_and_decodes_version_port_info_and_pad_data() {
    let ver_req = ClientRequest::Version { client_id: 42 };
    let encoded_ver = encode_client_request(&ver_req);
    assert_eq!(&encoded_ver[0..4], CLIENT_MAGIC);
    assert_eq!(decode_request(&encoded_ver), Some(ver_req));

    // Corrupting any byte breaks CRC-32 validation.
    let mut bad = encoded_ver.clone();
    bad[19] ^= 0xFF;
    assert_eq!(decode_request(&bad), None);

    let info_req = ClientRequest::PortInfo {
        client_id: 99,
        slots: vec![0, 1, 2, 3],
    };
    assert_eq!(
        decode_request(&encode_client_request(&info_req)),
        Some(info_req)
    );

    let mac = [0x02, 0x4C, 0x05, 0xE6, 0x0C, 0x01];
    let pad_req = ClientRequest::PadData {
        client_id: 7,
        flags: 1,
        slot: 0,
        mac,
    };
    assert_eq!(
        decode_request(&encode_client_request(&pad_req)),
        Some(pad_req)
    );

    // Server responses have valid DSUS magic, version 1001, and valid CRC-32.
    let ver_resp = encode_version_response(1234);
    assert_eq!(&ver_resp[0..4], SERVER_MAGIC);
    assert_eq!(
        u16::from_le_bytes([ver_resp[4], ver_resp[5]]),
        PROTOCOL_VERSION
    );
    assert_eq!(
        u32::from_le_bytes(ver_resp[16..20].try_into().unwrap()),
        MSG_TYPE_VERSION
    );
    let mut ver_check = ver_resp;
    let ver_crc = u32::from_le_bytes(ver_check[8..12].try_into().unwrap());
    ver_check[8..12].fill(0);
    assert_eq!(crc32(&ver_check), ver_crc);

    let slot_info = SlotInfo {
        slot: 0,
        state: SlotState::Connected,
        model: DeviceModel::FullGyro,
        connection: ConnectionType::Bluetooth,
        mac,
        battery: BatteryStatus::Full,
        name: "DualSense".to_owned(),
    };
    let port_resp = encode_port_info_response(1234, &slot_info);
    assert_eq!(port_resp.len(), 32);
    assert_eq!(
        u32::from_le_bytes(port_resp[16..20].try_into().unwrap()),
        MSG_TYPE_PORT_INFO
    );
    assert_eq!(port_resp[20], 0);
    assert_eq!(port_resp[21], SlotState::Connected as u8);
    assert_eq!(port_resp[22], DeviceModel::FullGyro as u8);
    assert_eq!(&port_resp[24..30], &mac);

    let sample = ImuSample {
        accel_g: [0.1, -0.98, 0.05],
        gyro_dps: [12.5, -4.25, 0.75],
        timestamp_us: 987_654_321,
    };
    let pad_resp = encode_pad_data_response(1234, &slot_info, 77, &sample);
    assert_eq!(pad_resp.len(), 100);
    assert_eq!(
        u16::from_le_bytes([pad_resp[6], pad_resp[7]]),
        (100 - HEADER_LEN) as u16
    );
    assert_eq!(
        u32::from_le_bytes(pad_resp[16..20].try_into().unwrap()),
        MSG_TYPE_PAD_DATA
    );
    assert_eq!(u32::from_le_bytes(pad_resp[32..36].try_into().unwrap()), 77);
    assert_eq!(
        u64::from_le_bytes(pad_resp[68..76].try_into().unwrap()),
        987_654_321
    );
    assert!((f32::from_le_bytes(pad_resp[76..80].try_into().unwrap()) - 0.1).abs() < 1e-6);
    assert!((f32::from_le_bytes(pad_resp[80..84].try_into().unwrap()) + 0.98).abs() < 1e-6);
    assert!((f32::from_le_bytes(pad_resp[88..92].try_into().unwrap()) - 12.5).abs() < 1e-6);
}

#[test]
fn subscription_tracker_expires_idle_clients_after_5_seconds() {
    let mut tracker = SubscriptionTracker::default();
    let peer = SocketAddr::V4(SocketAddrV4::new(Ipv4Addr::LOCALHOST, 40001));
    let mac = synthetic_mac(0x054c, 0x0ce6, 0);
    let t0 = Instant::now();

    tracker.subscribe(peer, 1, 0, mac, t0);
    assert!(tracker.prune_expired(t0 + Duration::from_secs(4)));
    assert_eq!(
        tracker.matching_clients(0, mac, t0 + Duration::from_secs(4)),
        vec![peer]
    );
    assert!(
        tracker
            .matching_clients(1, [0; 6], t0 + Duration::from_secs(4))
            .is_empty()
    );

    // After the 5-second DSU TTL without renewal, subscription expires cleanly.
    assert!(!tracker.prune_expired(t0 + SUBSCRIPTION_TTL + Duration::from_millis(1)));
    assert!(tracker.is_empty());
    assert_eq!(tracker.next_expiry(), None);
}

#[test]
fn imu_scaling_uses_hardware_resolution_and_defaults() {
    assert!((scale_accel_g(8192, 8192) - 1.0).abs() < 1e-6);
    assert!((scale_accel_g(4096, 4096) - 1.0).abs() < 1e-6);
    assert!((scale_accel_g(8192, 0) - (8192.0 / DEFAULT_ACCEL_RESOLUTION)).abs() < 1e-6);
    assert!((scale_gyro_dps(1024, 1024) - 1.0).abs() < 1e-6);
    assert!((scale_gyro_dps(1024, 0) - (1024.0 / DEFAULT_GYRO_RESOLUTION)).abs() < 1e-6);
}

#[test]
fn gyro_axis_filter_rejects_accel_only_and_sorts_event_nodes_numerically() {
    // Laptop 3-axis accelerometer: ABS_X/Y/Z (bits 0..=2) only, no gyro.
    assert!(!has_gyro_axes(&[0b0000_0111]));
    // Partial gyro missing ABS_RZ.
    assert!(!has_gyro_axes(&[0b0001_1111]));
    // Empty slice.
    assert!(!has_gyro_axes(&[]));
    // 6-DoF controller IMU: ABS_X/Y/Z + ABS_RX/RY/RZ (bits 0..=5).
    assert!(has_gyro_axes(&[0b0011_1111]));

    let mut nodes = vec![
        std::path::PathBuf::from("/dev/input/event10"),
        std::path::PathBuf::from("/dev/input/event2"),
        std::path::PathBuf::from("/dev/input/event1"),
    ];
    nodes.sort_by(|a, b| {
        event_node_index(a)
            .unwrap_or(u32::MAX)
            .cmp(&event_node_index(b).unwrap_or(u32::MAX))
            .then_with(|| a.cmp(b))
    });
    assert_eq!(
        nodes,
        vec![
            std::path::PathBuf::from("/dev/input/event1"),
            std::path::PathBuf::from("/dev/input/event2"),
            std::path::PathBuf::from("/dev/input/event10"),
        ]
    );
}

#[test]
fn loopback_udp_server_serves_version_and_port_info_on_ephemeral_port() {
    let server = DsuServer::start(0).expect("bind loopback DSU server");
    let addr = server.local_addr();
    assert_eq!(addr.ip(), std::net::IpAddr::V4(Ipv4Addr::LOCALHOST));
    assert!(server.status().running);
    assert_eq!(server.status().port, addr.port());

    let client = UdpSocket::bind(SocketAddr::V4(SocketAddrV4::new(Ipv4Addr::LOCALHOST, 0)))
        .expect("bind loopback client");
    client
        .set_read_timeout(Some(Duration::from_secs(2)))
        .expect("set timeout");

    // 1. Version handshake (0x100000).
    let req = encode_client_request(&ClientRequest::Version { client_id: 1 });
    client.send_to(&req, addr).expect("send version req");
    let mut resp = [0u8; 128];
    let (n, from) = client.recv_from(&mut resp).expect("recv version resp");
    assert_eq!(from, addr);
    assert_eq!(n, 22);
    assert_eq!(&resp[0..4], SERVER_MAGIC);
    assert_eq!(
        u32::from_le_bytes(resp[16..20].try_into().unwrap()),
        MSG_TYPE_VERSION
    );
    assert_eq!(
        u16::from_le_bytes(resp[20..22].try_into().unwrap()),
        PROTOCOL_VERSION
    );

    // 2. Port info request for slots 0 and 1 (0x100001).
    let req = encode_client_request(&ClientRequest::PortInfo {
        client_id: 1,
        slots: vec![0, 1],
    });
    client.send_to(&req, addr).expect("send port info req");
    for expected_slot in [0u8, 1u8] {
        let (n, _) = client.recv_from(&mut resp).expect("recv port info resp");
        assert_eq!(n, 32);
        assert_eq!(
            u32::from_le_bytes(resp[16..20].try_into().unwrap()),
            MSG_TYPE_PORT_INFO
        );
        assert_eq!(resp[20], expected_slot);
    }

    // 3. Pad data subscription request (0x100002) should not panic or stall shutdown.
    let req = encode_client_request(&ClientRequest::PadData {
        client_id: 1,
        flags: 0,
        slot: 0,
        mac: [0; 6],
    });
    client.send_to(&req, addr).expect("send pad data req");

    drop(server);
}
