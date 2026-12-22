use std::net::{IpAddr, Ipv4Addr, Ipv6Addr};

use invok_rs::crypto::EncryptionService;
use invok_rs::util::sanitizer::sanitize_tool_response_str;
use invok_rs::util::ssrf::{check_ip_policy, normalize_host};
use invok_rs::util::template::interpolate_body_template;
use invok_rs::util::toon::to_toon;
use invok_rs::util::yaml_parser::parse_yaml_to_json;
use proptest::prelude::*;
use serde_json::{json, Map, Value};

fn arb_json_leaf() -> impl Strategy<Value = Value> {
    prop_oneof![
        Just(Value::Null),
        any::<bool>().prop_map(Value::Bool),
        (-100_000i64..100_000i64).prop_map(|n| json!(n)),
        "\\PC{0,32}".prop_map(Value::String),
    ]
}

fn arb_json_value() -> impl Strategy<Value = Value> {
    arb_json_leaf().prop_recursive(3, 64, 8, |inner| {
        prop_oneof![
            prop::collection::vec(inner.clone(), 0..6).prop_map(Value::Array),
            prop::collection::vec(("[a-zA-Z_][a-zA-Z0-9_]{0,10}", inner), 0..6).prop_map(
                |entries| {
                    let mut map = Map::new();
                    for (k, v) in entries {
                        map.insert(k, v);
                    }
                    Value::Object(map)
                }
            ),
        ]
    })
}

proptest! {
    #[test]
    fn template_interpolation_always_produces_valid_json(
        title in "\\PC{0,64}",
        description in ".*{0,128}",
        count in -1_000_000i64..1_000_000i64,
        include_opt_str in any::<bool>(),
        opt_str in "\\PC{0,32}",
        include_opt_num in any::<bool>(),
        opt_num in -1_000i64..1_000i64,
    ) {
        let tpl = r#"{"title":"{{title}}","description":"{{description}}","count":{{count}},"optStr":"{{optStr}}","optNum":{{optNum}}}"#;
        let mut params = Map::new();
        params.insert("title".to_string(), json!(title));
        params.insert("description".to_string(), json!(description));
        params.insert("count".to_string(), json!(count));
        if include_opt_str {
            params.insert("optStr".to_string(), json!(opt_str));
        }
        if include_opt_num {
            params.insert("optNum".to_string(), json!(opt_num));
        }

        let rendered = interpolate_body_template(tpl, &params);
        let parsed: Value = serde_json::from_str(&rendered)
            .expect("interpolated template must always produce valid JSON");

        // Empty strings are intentionally pruned by interpolate_body_template so optional
        // fields don't overwrite ERP records with "". Non-empty strings — even those
        // containing `{{`, `}}`, or `{{otherParam}}` — must be preserved verbatim.
        if title.is_empty() {
            prop_assert!(parsed.get("title").is_none());
        } else {
            prop_assert_eq!(parsed["title"].as_str(), Some(title.as_str()));
        }
        if description.is_empty() {
            prop_assert!(parsed.get("description").is_none());
        } else {
            prop_assert_eq!(parsed["description"].as_str(), Some(description.as_str()));
        }
        prop_assert_eq!(parsed["count"].as_i64(), Some(count));
        if !include_opt_str || opt_str.is_empty() {
            prop_assert!(parsed.get("optStr").is_none());
        } else {
            prop_assert_eq!(parsed["optStr"].as_str(), Some(opt_str.as_str()));
        }
        if !include_opt_num {
            prop_assert!(parsed.get("optNum").is_none());
        } else {
            prop_assert_eq!(parsed["optNum"].as_i64(), Some(opt_num));
        }
    }

    #[test]
    fn toon_never_panics_and_preserves_keys(value in arb_json_value()) {
        let out = to_toon(&value);
        if let Value::Object(map) = &value {
            if !map.is_empty() {
                for key in map.keys() {
                    prop_assert!(
                        out.contains(key),
                        "TOON output missing top-level key {key:?}: {out}"
                    );
                }
            }
        }
    }

    #[test]
    fn sanitizer_always_wraps_and_prevents_tag_breakout(raw in ".*{0,200}") {
        let sanitized = sanitize_tool_response_str(Some(&raw));
        prop_assert!(sanitized.starts_with("<UntrustedExternalContent>\n"));
        prop_assert!(sanitized.ends_with("\n</UntrustedExternalContent>"));
        let inner = &sanitized["<UntrustedExternalContent>\n".len()..sanitized.len() - "\n</UntrustedExternalContent>".len()];
        let inner_lower = inner.to_ascii_lowercase();
        prop_assert!(!inner_lower.contains("</untrustedexternalcontent>"));
        prop_assert!(!inner_lower.contains("<untrustedexternalcontent>"));
    }

    #[test]
    fn ssrf_blocks_random_private_and_mapped_ips(
        b in 0u8..=255u8,
        c in 0u8..=255u8,
        d in 0u8..=255u8,
        allow_private in any::<bool>(),
        allowlisted in any::<bool>(),
    ) {
        // Loopback, RFC1918 10/8, 192.168/16, link-local 169.254/16
        for v4 in [
            Ipv4Addr::new(127, b, c, d),
            Ipv4Addr::new(10, b, c, d),
            Ipv4Addr::new(192, 168, c, d),
            Ipv4Addr::new(169, 254, c, d),
        ] {
            prop_assert!(!check_ip_policy(IpAddr::V4(v4), false, false));

            let mapped = v4.to_ipv6_mapped();
            prop_assert!(!check_ip_policy(IpAddr::V6(mapped), false, false));

            let o = v4.octets();
            let hi = ((o[0] as u16) << 8) | (o[1] as u16);
            let lo = ((o[2] as u16) << 8) | (o[3] as u16);
            let nat64 = Ipv6Addr::new(0x0064, 0xff9b, 0, 0, 0, 0, hi, lo);
            prop_assert!(!check_ip_policy(IpAddr::V6(nat64), false, false));
        }

        // Metadata IPs stay blocked even with allow_private=true and allowlisted=true
        for meta in [
            IpAddr::V4(Ipv4Addr::new(169, 254, 169, 254)),
            IpAddr::V4(Ipv4Addr::new(169, 254, 170, 2)),
            IpAddr::V4(Ipv4Addr::new(100, 100, 100, 200)),
            IpAddr::V6(Ipv6Addr::new(0xfd00, 0x0ec2, 0, 0, 0, 0, 0, 0x0254)),
            IpAddr::V6(Ipv4Addr::new(169, 254, 169, 254).to_ipv6_mapped()),
        ] {
            prop_assert!(!check_ip_policy(meta, allow_private, allowlisted));
        }

        // Hostname normalization is idempotent
        let norm1 = normalize_host("  [EXAMPLE.COM.]  ");
        let norm2 = normalize_host(&norm1);
        prop_assert_eq!(norm1, "example.com");
        prop_assert_eq!(norm2, "example.com");
    }

    #[test]
    fn aes_gcm_roundtrips_arbitrary_secrets(secret in ".{1,256}") {
        let enc = EncryptionService::new("invok-property-test-key-32-bytes!", true).unwrap();
        let ct1 = enc.encrypt(&secret).unwrap();
        let ct2 = enc.encrypt(&secret).unwrap();
        prop_assert!(ct1.starts_with("v3:"));
        prop_assert!(ct2.starts_with("v3:"));
        prop_assert_ne!(&ct1, &ct2);
        prop_assert_eq!(enc.decrypt(&ct1).unwrap(), secret.as_str());
        prop_assert_eq!(enc.decrypt(&ct2).unwrap(), secret.as_str());
    }

    #[test]
    fn yaml_parser_never_panics_on_arbitrary_utf8(input in ".*{0,300}") {
        let _ = parse_yaml_to_json(&input);
    }
}
