//! Legacy region values round-trip without selecting a regional host.

use solana_kit_helius::sender::SenderRegion;

#[test]
fn every_legacy_region_uses_the_credential_free_mainnet_gateway() {
    for (region, key) in [
        (SenderRegion::Default, "Default"),
        (SenderRegion::UsSlc, "US_SLC"),
        (SenderRegion::UsEast, "US_EAST"),
        (SenderRegion::EuWest, "EU_WEST"),
        (SenderRegion::EuCentral, "EU_CENTRAL"),
        (SenderRegion::EuNorth, "EU_NORTH"),
        (SenderRegion::ApSingapore, "AP_SINGAPORE"),
        (SenderRegion::ApTokyo, "AP_TOKYO"),
    ] {
        let encoded = serde_json::to_value(region).expect("legacy region");
        assert_eq!(encoded, key);
        assert_eq!(
            serde_json::from_value::<SenderRegion>(encoded).expect("deserialize legacy key"),
            region
        );
        assert_eq!(region.origin(), "https://mainnet.helius-rpc.com");
        assert_eq!(region.fast_url(), "https://mainnet.helius-rpc.com/fast");
    }
}
