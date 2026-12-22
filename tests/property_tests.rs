use std::net::{IpAddr, Ipv4Addr, Ipv6Addr};

use axum::http::{HeaderMap, HeaderValue};
use invok_rs::config::ClientIpMode;
use invok_rs::crypto::EncryptionService;
use invok_rs::middleware::csrf::normalize_origin;
use invok_rs::services::mcp_bridge_export::{derive_binary_name, env_prefix};
use invok_rs::services::n8n_export::sanitize_node_name;
use invok_rs::services::openapi_parser::{parse_openapi_spec, slugify};
use invok_rs::util::client_ip::{is_trusted_proxy_ip, parse_valid_ip, resolve_client_ip};
use invok_rs::util::csv::{escape_cell, format_row};
use invok_rs::util::egress_scrubber::{scrub_string, scrub_value};
use invok_rs::util::log_obfuscator::obfuscate;
use invok_rs::util::sanitizer::sanitize_tool_response_str;
use invok_rs::util::ssrf::{check_ip_policy, normalize_host};
use invok_rs::util::template::interpolate_body_template;
use invok_rs::util::toon::to_toon;
use invok_rs::util::yaml_parser::parse_yaml_to_json;
use invok_rs::util::zip_writer::{crc32_ieee, ZipBuilder};
use proptest::prelude::*;
use serde_json::{json, Map, Value};

fn parse_rfc4180_row(row: &str) -> Result<Vec<String>, String> {
    let body = row
        .strip_suffix('\n')
        .ok_or_else(|| "missing trailing newline".to_string())?;
    let mut chars = body.chars().peekable();
    let mut fields = Vec::new();

    loop {
        let mut field = String::new();
        if chars.peek() == Some(&'"') {
            chars.next(); // consume opening quote
            let mut closed = false;
            while let Some(ch) = chars.next() {
                if ch == '"' {
                    if chars.peek() == Some(&'"') {
                        chars.next();
                        field.push('"');
                    } else {
                        closed = true;
                        break;
                    }
                } else {
                    field.push(ch);
                }
            }
            if !closed {
                return Err("unterminated quoted field".to_string());
            }
            fields.push(field);
            match chars.next() {
                Some(',') => continue,
                None => break,
                Some(other) => return Err(format!("unexpected char after quote: {other:?}")),
            }
        } else {
            while let Some(&ch) = chars.peek() {
                if ch == ',' {
                    break;
                }
                if ch == '"' || ch == '\r' || ch == '\n' {
                    return Err(format!("unexpected char in unquoted field: {ch:?}"));
                }
                field.push(ch);
                chars.next();
            }
            fields.push(field);
            match chars.next() {
                Some(',') => continue,
                None => break,
                Some(other) => return Err(format!("unexpected delimiter: {other:?}")),
            }
        }
    }

    Ok(fields)
}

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

    #[test]
    fn egress_scrubber_redacts_jwts_pems_and_generic_tokens_in_nested_json(
        h in "[a-zA-Z0-9_-]{6,24}",
        p in "[a-zA-Z0-9_-]{6,24}",
        s in "[a-zA-Z0-9_-]{6,24}",
        tok in "[A-Za-z0-9_~+/]{20,40}",
        pem_kind in prop_oneof![
            Just(""),
            Just("RSA "),
            Just("OPENSSH "),
            Just("EC "),
            Just("ENCRYPTED "),
        ],
        pem_body in "[A-Za-z0-9+/=\\n]{16,64}",
        noise in ".*{0,80}",
    ) {
        let _ = scrub_string(&noise);

        let jwt = format!("eyJ{h}.{p}.{s}");
        let pem = format!(
            "-----BEGIN {pem_kind}PRIVATE KEY-----\n{pem_body}\n-----END {pem_kind}PRIVATE KEY-----"
        );
        let input = json!({
            "auth": format!("Bearer {jwt}"),
            "nested": [format!("api_key={tok}"), pem],
            "count": 7,
            "ok": true,
        });

        let scrubbed = scrub_value(input);
        let serialized = serde_json::to_string(&scrubbed).unwrap();
        prop_assert!(!serialized.contains(&jwt), "JWT leaked: {serialized}");
        prop_assert!(!serialized.contains(&tok), "generic token leaked: {serialized}");
        prop_assert!(!serialized.contains(&pem), "PEM leaked: {serialized}");
        prop_assert!(scrubbed["auth"].as_str().unwrap().contains("[REDACTED_SECRET]"));
        prop_assert!(scrubbed["nested"][0].as_str().unwrap().contains("[REDACTED_SECRET]"));
        prop_assert!(scrubbed["nested"][1].as_str().unwrap().contains("[REDACTED_SECRET]"));
        prop_assert_eq!(scrubbed["count"].as_i64(), Some(7));
        prop_assert_eq!(scrubbed["ok"].as_bool(), Some(true));
    }

    #[test]
    fn log_obfuscator_masks_sensitive_json_keys_and_kv_strings(
        secret in "[A-Za-z0-9!@#$%^&()_+=]{10,40}",
        safe_val in "[a-zA-Z0-9 _-]{1,24}",
        sens_key in prop_oneof![
            Just("password"),
            Just("apiKey"),
            Just("access_token"),
            Just("clientSecret"),
            Just("authHeader"),
            Just("userCredential"),
        ],
        kv_key in prop_oneof![
            Just("password"),
            Just("token"),
            Just("secret"),
            Just("key"),
            Just("PASSWORD"),
            Just("Token"),
        ],
    ) {
        prop_assert_eq!(obfuscate(None), None);

        let payload = json!({
            "user": safe_val,
            sens_key: secret,
            "nested": {
                "items": [
                    { sens_key: secret },
                ],
            },
        });
        let raw_json = serde_json::to_string(&payload).unwrap();
        let masked_json = obfuscate(Some(&raw_json)).unwrap();
        prop_assert!(!masked_json.contains(&secret), "secret leaked in JSON: {masked_json}");
        let parsed: Value = serde_json::from_str(&masked_json).unwrap();
        prop_assert_eq!(parsed["user"].as_str(), Some(safe_val.as_str()));
        prop_assert_eq!(parsed[sens_key].as_str(), Some("******"));
        prop_assert_eq!(parsed["nested"]["items"][0][sens_key].as_str(), Some("******"));

        let kv = format!("user=alice&{kv_key}={secret}");
        let masked_kv = obfuscate(Some(&kv)).unwrap();
        prop_assert_eq!(masked_kv.as_str(), "****** (Obfuscated non-JSON strict string)");
        prop_assert!(!masked_kv.contains(&secret));
    }

    #[test]
    fn csrf_normalize_origin_is_idempotent_and_strips_non_origin_parts(
        raw in ".*{0,160}",
        scheme in prop_oneof![Just("http"), Just("HTTP"), Just("https"), Just("HTTPS")],
        host in prop_oneof![
            Just("127.0.0.1"),
            Just("Example.COM"),
            Just("sub.api.dev"),
            Just("[::1]"),
        ],
        port in prop::option::of(1u16..=65535u16),
        path in "/[a-z0-9/_-]{0,20}",
        query in "[a-z0-9=&]{0,20}",
        frag in "[a-z0-9_-]{0,12}",
        with_userinfo in any::<bool>(),
    ) {
        if let Some(norm) = normalize_origin(&raw) {
            prop_assert_eq!(normalize_origin(&norm), Some(norm.clone()));
            prop_assert!(norm.starts_with("http://") || norm.starts_with("https://"));
            let norm_lower = norm.to_ascii_lowercase();
            prop_assert_eq!(norm.as_str(), norm_lower.as_str());
            prop_assert!(!norm.contains('?'));
            prop_assert!(!norm.contains('#'));
            prop_assert!(!norm.chars().any(char::is_whitespace));
            let after_scheme = norm.split_once("://").unwrap().1;
            prop_assert!(!after_scheme.contains('/'));
            prop_assert!(!norm.contains("127.0.0.1"));
            if norm.starts_with("http://") {
                prop_assert!(!norm.ends_with(":80"));
            } else {
                prop_assert!(!norm.ends_with(":443"));
            }
        }

        let userinfo = if with_userinfo { "user:pass@" } else { "" };
        let port_str = port.map(|p| format!(":{p}")).unwrap_or_default();
        let query_str = if query.is_empty() {
            String::new()
        } else {
            format!("?{query}")
        };
        let frag_str = if frag.is_empty() {
            String::new()
        } else {
            format!("#{frag}")
        };
        let built = format!("{scheme}://{userinfo}{host}{port_str}{path}{query_str}{frag_str}");
        let norm = normalize_origin(&built).expect("structured http(s) origin must normalize");
        prop_assert_eq!(normalize_origin(&norm), Some(norm.clone()));
        prop_assert!(!norm.contains('@'));
        prop_assert!(!norm.contains('?'));
        prop_assert!(!norm.contains('#'));
        let expected_scheme = scheme.to_ascii_lowercase();
        let expected_host = if host == "127.0.0.1" {
            "localhost".to_string()
        } else {
            host.to_ascii_lowercase()
        };
        let expected_port = match port {
            Some(p)
                if !((expected_scheme == "http" && p == 80)
                    || (expected_scheme == "https" && p == 443)) =>
            {
                format!(":{p}")
            }
            _ => String::new(),
        };
        prop_assert_eq!(norm, format!("{expected_scheme}://{expected_host}{expected_port}"));

        for invalid in [
            "ftp://example.com",
            "ws://example.com",
            "wss://example.com",
            "javascript:alert(1)",
            "file:///etc/passwd",
            "null",
            "",
        ] {
            prop_assert_eq!(normalize_origin(invalid), None);
        }
    }

    #[test]
    fn client_ip_blocks_spoofed_headers_from_public_remotes(
        a in 0u8..=255u8,
        b in 0u8..=255u8,
        c in 0u8..=255u8,
        d in 0u8..=255u8,
        sa in 0u8..=255u8,
        sb in 0u8..=255u8,
        sc in 0u8..=255u8,
        sd in 0u8..=255u8,
        raw_hdr in ".*{0,80}",
    ) {
        let remote = Ipv4Addr::new(a, b, c, d);
        let spoof = Ipv4Addr::new(sa, sb, sc, sd);
        prop_assume!(!is_trusted_proxy_ip(IpAddr::V4(remote)));

        let spoof_str = spoof.to_string();
        let mut headers = HeaderMap::new();
        let hv = HeaderValue::from_str(&spoof_str).unwrap();
        headers.insert("cf-connecting-ip", hv.clone());
        headers.insert("x-forwarded-for", hv.clone());
        headers.insert("x-real-ip", hv);

        let expected = remote.to_string();
        prop_assert_eq!(
            resolve_client_ip(&ClientIpMode::Direct, &headers, Some(IpAddr::V4(remote))),
            expected.as_str()
        );
        prop_assert_eq!(
            resolve_client_ip(&ClientIpMode::Auto, &headers, Some(IpAddr::V4(remote))),
            expected.as_str()
        );

        for proxy in [Ipv4Addr::new(127, 0, 0, 1), Ipv4Addr::new(10, 0, 0, 1)] {
            prop_assert_eq!(
                resolve_client_ip(&ClientIpMode::Auto, &headers, Some(IpAddr::V4(proxy))),
                spoof_str.as_str()
            );

            let mut bad_headers = HeaderMap::new();
            bad_headers.insert("cf-connecting-ip", HeaderValue::from_static("not-an-ip"));
            prop_assert_eq!(
                resolve_client_ip(&ClientIpMode::Auto, &bad_headers, Some(IpAddr::V4(proxy))),
                proxy.to_string()
            );
        }

        if let Some(valid) = parse_valid_ip(&raw_hdr) {
            prop_assert!(valid.parse::<IpAddr>().is_ok());
            let valid_lower = valid.to_ascii_lowercase();
            prop_assert_eq!(valid.as_str(), valid_lower.as_str());
        }
    }

    #[test]
    fn openapi_parser_never_panics_and_slugify_is_safe(
        raw in ".*{0,256}",
        name in ".*{0,120}",
    ) {
        let _ = parse_openapi_spec(&raw);

        let safe_title = slugify(&name);
        let cyclic = json!({
            "openapi": "3.0.1",
            "info": { "title": safe_title },
            "servers": [{ "url": "https://api.example.com" }],
            "components": {
                "schemas": {
                    "Node": { "$ref": "#/components/schemas/Node" }
                }
            },
            "paths": {
                "/nodes": {
                    "post": {
                        "operationId": "createNode",
                        "requestBody": {
                            "content": {
                                "application/json": {
                                    "schema": { "$ref": "#/components/schemas/Node" }
                                }
                            }
                        }
                    }
                }
            }
        });
        let _ = parse_openapi_spec(&serde_json::to_string(&cyclic).unwrap());

        let slug = slugify(&name);
        prop_assert!(slug.chars().all(|ch| ch.is_ascii_lowercase() || ch.is_ascii_digit() || ch == '-'));
        prop_assert!(!slug.starts_with('-'));
        prop_assert!(!slug.ends_with('-'));
        prop_assert!(!slug.contains("--"));
        prop_assert_eq!(slugify(&slug), slug);
    }

    #[test]
    fn csv_escape_and_format_row_roundtrips_rfc4180(
        cells in prop::collection::vec(prop::option::of(".*{0,48}"), 1..10),
    ) {
        prop_assert!(escape_cell(None).is_empty());

        let row = format_row(cells.iter().map(|c| c.as_deref()));
        prop_assert!(row.ends_with('\n'));

        let expected: Vec<String> = cells
            .iter()
            .map(|c| c.clone().unwrap_or_default())
            .collect();
        let parsed = parse_rfc4180_row(&row)
            .unwrap_or_else(|e| panic!("failed to parse RFC 4180 row {row:?}: {e}"));
        prop_assert_eq!(parsed, expected);
    }

    #[test]
    fn zip_builder_produces_valid_pkware_archive_with_matching_crc32(
        entries in prop::collection::vec(
            ("[a-zA-Z0-9_./-]{1,32}", prop::collection::vec(any::<u8>(), 0..512)),
            0..8,
        ),
    ) {
        let mut zb = ZipBuilder::new();
        for (name, data) in &entries {
            zb.add_file(name.as_str(), data);
        }
        let bytes = zb.finish();
        prop_assert!(bytes.len() >= 22);

        let eocd_start = bytes.len() - 22;
        let read_u16 = |off: usize| u16::from_le_bytes([bytes[off], bytes[off + 1]]);
        let read_u32 = |off: usize| {
            u32::from_le_bytes([bytes[off], bytes[off + 1], bytes[off + 2], bytes[off + 3]])
        };

        prop_assert_eq!(read_u32(eocd_start), 0x0605_4b50);
        prop_assert_eq!(read_u16(eocd_start + 8), entries.len() as u16);
        prop_assert_eq!(read_u16(eocd_start + 10), entries.len() as u16);
        let cd_size = read_u32(eocd_start + 12) as usize;
        let cd_offset = read_u32(eocd_start + 16) as usize;
        prop_assert_eq!(cd_offset + cd_size, eocd_start);

        let mut cursor = cd_offset;
        for (expected_name, expected_data) in &entries {
            let expected_crc = crc32_ieee(expected_data);
            let expected_len = expected_data.len() as u32;

            prop_assert_eq!(read_u32(cursor), 0x0201_4b50);
            prop_assert_eq!(read_u32(cursor + 16), expected_crc);
            prop_assert_eq!(read_u32(cursor + 20), expected_len);
            prop_assert_eq!(read_u32(cursor + 24), expected_len);
            let cd_name_len = read_u16(cursor + 28) as usize;
            let local_offset = read_u32(cursor + 42) as usize;
            let cd_name = std::str::from_utf8(&bytes[cursor + 46..cursor + 46 + cd_name_len]).unwrap();
            prop_assert_eq!(cd_name, expected_name.as_str());
            cursor += 46 + cd_name_len;

            prop_assert_eq!(read_u32(local_offset), 0x0403_4b50);
            prop_assert_eq!(read_u32(local_offset + 14), expected_crc);
            prop_assert_eq!(read_u32(local_offset + 18), expected_len);
            prop_assert_eq!(read_u32(local_offset + 22), expected_len);
            let lf_name_len = read_u16(local_offset + 26) as usize;
            let lf_name_start = local_offset + 30;
            let lf_name = std::str::from_utf8(&bytes[lf_name_start..lf_name_start + lf_name_len]).unwrap();
            prop_assert_eq!(lf_name, expected_name.as_str());
            let data_start = lf_name_start + lf_name_len;
            prop_assert_eq!(&bytes[data_start..data_start + expected_data.len()], expected_data.as_slice());
        }
        prop_assert_eq!(cursor, eocd_start);
    }

    #[test]
    fn exporters_produce_safe_binary_env_and_node_names(
        raw_server in ".*{0,100}",
        raw_code in prop::option::of(".*{0,80}"),
        raw_node in ".*{0,140}",
    ) {
        let bin = derive_binary_name(&raw_server);
        prop_assert!(!bin.is_empty());
        prop_assert!(bin.chars().all(|ch| ch.is_ascii_lowercase() || ch.is_ascii_digit() || ch == '-'));
        prop_assert!(!bin.starts_with('-'));
        prop_assert!(!bin.ends_with('-'));
        prop_assert!(!bin.contains("--"));
        prop_assert!(bin == "mcp" || bin.ends_with("-mcp"));
        prop_assert_eq!(derive_binary_name(&bin), bin);

        let env = env_prefix(raw_code.as_deref());
        prop_assert!(!env.is_empty());
        prop_assert!(env.chars().all(|ch| ch.is_ascii_uppercase() || ch.is_ascii_digit() || ch == '_'));
        prop_assert!(!env.starts_with('_'));
        prop_assert!(!env.ends_with('_'));
        prop_assert_eq!(env_prefix(Some(&env)), env);

        let node = sanitize_node_name(&raw_node);
        prop_assert!(!node.is_empty());
        prop_assert!(node.chars().count() <= 60);
        prop_assert!(!node.contains('"'));
        prop_assert!(!node.contains('\''));
        prop_assert!(!node.contains('<'));
        prop_assert!(!node.contains('>'));
        prop_assert_eq!(node.as_str(), node.trim());
    }
}
