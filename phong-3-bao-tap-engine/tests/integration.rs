#[cfg(test)]
mod tests {
    use phong_3_bao_tap_engine::engine::Engine;
    use phong_3_bao_tap_engine::input::InputMethod;

    /// Helper: feed a string of ASCII keys and return the UTF-8 output
    fn type_word(engine: &mut Engine, keys: &str) -> String {
        engine.reset();
        let mut total_output = Vec::<u8>::new();

        for ch in keys.bytes() {
            let res = engine.process(ch as u32);
            if res.processed {
                // Remove backspaces worth of bytes from accumulated output
                for _ in 0..res.backspaces {
                    // Pop one UTF-8 character from total_output
                    let s = String::from_utf8_lossy(&total_output).to_string();
                    let mut chars: Vec<char> = s.chars().collect();
                    if !chars.is_empty() {
                        chars.pop();
                    }
                    total_output = chars.iter().collect::<String>().into_bytes();
                }
                total_output.extend_from_slice(&res.output);
            } else {
                // Key not processed by engine, pass through as-is
                total_output.push(ch);
            }
        }
        String::from_utf8_lossy(&total_output).to_string()
    }

    #[test]
    fn test_telex_basic_vowels() {
        let mut engine = Engine::new();
        engine.set_input_method(InputMethod::Telex);

        // aa -> â
        assert_eq!(type_word(&mut engine, "taan"), "tân");
        // oo -> ô
        assert_eq!(type_word(&mut engine, "toon"), "tôn");
        // ee -> ê
        assert_eq!(type_word(&mut engine, "teen"), "tên");
    }

    #[test]
    fn test_telex_thuee_bug() {
        let mut engine = Engine::new();
        engine.set_input_method(InputMethod::Telex);

        // "thuee" → "thuê" (roof on e after multi-vowel ue)
        assert_eq!(type_word(&mut engine, "thuee"), "thuê");
        // "khuee" → "khuê"
        assert_eq!(type_word(&mut engine, "khuee"), "khuê");
        // "muoons" → "muốn"
        assert_eq!(type_word(&mut engine, "muoons"), "muốn");
    }

    #[test]
    fn test_telex_thuee_detail() {
        // Detailed test showing each keystroke's result
        let mut engine = Engine::new();
        engine.set_input_method(InputMethod::Telex);

        engine.reset();
        let r_t = engine.process(b't' as u32);
        assert!(!r_t.processed, "t should not be processed");

        let r_h = engine.process(b'h' as u32);
        assert!(!r_h.processed, "h should not be processed");

        let r_u = engine.process(b'u' as u32);
        assert!(!r_u.processed, "u should not be processed");

        let r_e1 = engine.process(b'e' as u32);
        assert!(!r_e1.processed, "first e should not be processed (fallback from RoofE)");

        let r_e2 = engine.process(b'e' as u32);
        assert!(r_e2.processed, "second e should be processed (add roof)");
        assert_eq!(r_e2.backspaces, 1, "should backspace 1 char");
        let output = String::from_utf8_lossy(&r_e2.output).to_string();
        assert_eq!(output, "ê", "output should be ê");
    }

    #[test]
    fn test_telex_tones() {
        let mut engine = Engine::new();
        engine.set_input_method(InputMethod::Telex);

        // s = sắc
        assert_eq!(type_word(&mut engine, "bas"), "bá");
        // f = huyền
        assert_eq!(type_word(&mut engine, "baf"), "bà");
        // r = hỏi
        assert_eq!(type_word(&mut engine, "bar"), "bả");
        // x = ngã
        assert_eq!(type_word(&mut engine, "bax"), "bã");
        // j = nặng
        assert_eq!(type_word(&mut engine, "baj"), "bạ");
    }

    #[test]
    fn test_telex_free_tone_after_consonant() {
        let mut engine = Engine::new();
        engine.set_input_method(InputMethod::Telex);

        // Tone after final consonant (free marking)
        assert_eq!(type_word(&mut engine, "muonf"), "muòn");
        assert_eq!(type_word(&mut engine, "muoons"), "muốn");
        assert_eq!(type_word(&mut engine, "chaof"), "chào");
        assert_eq!(type_word(&mut engine, "toons"), "tốn");
        assert_eq!(type_word(&mut engine, "banr"), "bản");
        assert_eq!(type_word(&mut engine, "tangf"), "tàng");
    }

    #[test]
    fn test_telex_dd() {
        let mut engine = Engine::new();
        engine.set_input_method(InputMethod::Telex);

        assert_eq!(type_word(&mut engine, "ddi"), "đi");
    }

    #[test]
    fn test_telex_uo_hook() {
        let mut engine = Engine::new();
        engine.set_input_method(InputMethod::Telex);

        // uw -> ư
        assert_eq!(type_word(&mut engine, "tuw"), "tư");
        // ow -> ơ
        assert_eq!(type_word(&mut engine, "tow"), "tơ");
    }

    #[test]
    fn test_telex_aw_bowl() {
        let mut engine = Engine::new();
        engine.set_input_method(InputMethod::Telex);

        // aw -> ă
        assert_eq!(type_word(&mut engine, "taw"), "tă");
    }

    #[test]
    fn test_telex_w_standalone() {
        let mut engine = Engine::new();
        engine.set_input_method(InputMethod::Telex);

        // Standalone w produces ư in Telex
        assert_eq!(type_word(&mut engine, "w"), "ư");
        // ww undoes ư back to w
        assert_eq!(type_word(&mut engine, "ww"), "w");
    }

    #[test]
    fn test_telex_ww_then_continue_typing() {
        let mut engine = Engine::new();
        engine.set_input_method(InputMethod::Telex);

        // ww -> w, then typing vowel 'a' produces "wa"
        assert_eq!(type_word(&mut engine, "wwa"), "wa");
    }

    #[test]
    fn test_telex_w_consecutive() {
        let mut engine = Engine::new();
        engine.set_input_method(InputMethod::Telex);

        // w -> ư, ww -> w, www -> ww
        assert_eq!(type_word(&mut engine, "w"), "ư");
        assert_eq!(type_word(&mut engine, "ww"), "w");
        assert_eq!(type_word(&mut engine, "www"), "ww");
    }

    #[test]
    fn test_telex_w_undo_with_tone() {
        let mut engine = Engine::new();
        engine.set_input_method(InputMethod::Telex);

        // w -> ư, s -> ứ, w -> reverts ứ to w
        assert_eq!(type_word(&mut engine, "ws"), "ứ");
        assert_eq!(type_word(&mut engine, "wsw"), "w");
    }

    #[test]
    fn test_simple_telex_default_w_to_uh_and_literal_brackets() {
        let mut engine = Engine::new();
        assert_eq!(engine.input.get_im(), InputMethod::SimpleTelex);

        // Built-in w -> ư, ww -> w, and vowel hooks
        assert_eq!(type_word(&mut engine, "w"), "ư");
        assert_eq!(type_word(&mut engine, "W"), "Ư");
        assert_eq!(type_word(&mut engine, "ww"), "w");
        assert_eq!(type_word(&mut engine, "tuw"), "tư");
        assert_eq!(type_word(&mut engine, "tow"), "tơ");
        assert_eq!(type_word(&mut engine, "taw"), "tă");

        // Brackets stay literal in SimpleTelex (unlike Telex)
        assert_eq!(type_word(&mut engine, "["), "[");
        assert_eq!(type_word(&mut engine, "]"), "]");
        assert_eq!(type_word(&mut engine, "{"), "{");
        assert_eq!(type_word(&mut engine, "}"), "}");
        assert_eq!(type_word(&mut engine, "[a]"), "[a]");
        assert_eq!(type_word(&mut engine, "{b}"), "{b}");

        engine.set_input_method(InputMethod::Telex);
        assert_eq!(type_word(&mut engine, "["), "ơ");
        assert_eq!(type_word(&mut engine, "]"), "ư");
        assert_eq!(type_word(&mut engine, "{"), "Ơ");
        assert_eq!(type_word(&mut engine, "}"), "Ư");
    }

    #[test]
    fn test_muowjt_muowt() {
        let mut engine = Engine::new();
        engine.set_input_method(InputMethod::Telex);

        // Issue #10: muowjt phải ra mượt
        assert_eq!(type_word(&mut engine, "muowjt"), "mượt");
        assert_eq!(type_word(&mut engine, "muowtj"), "mượt");
        assert_eq!(type_word(&mut engine, "muotwj"), "mượt");
    }

    #[test]
    fn test_backspace_after_space_restores() {
        let mut engine = Engine::new();
        engine.set_input_method(InputMethod::Telex);

        // Type "no", space resets, backspace should restore so we can add tone
        engine.reset();
        let mut buf = Vec::<u8>::new();

        // Type 'n'
        let r = engine.process(b'n' as u32);
        if r.processed {
            pop_chars(&mut buf, r.backspaces);
            buf.extend_from_slice(&r.output);
        } else {
            buf.push(b'n');
        }

        // Type 'o'
        let r = engine.process(b'o' as u32);
        if r.processed {
            pop_chars(&mut buf, r.backspaces);
            buf.extend_from_slice(&r.output);
        } else {
            buf.push(b'o');
        }
        assert_eq!(String::from_utf8_lossy(&buf).as_ref(), "no");

        // Type space (triggers soft reset)
        let r = engine.process(b' ' as u32);
        assert!(!r.processed); // space not processed
        buf.push(b' ');
        assert_eq!(String::from_utf8_lossy(&buf).as_ref(), "no ");

        // Backspace (should restore engine state)
        let r = engine.process_backspace();
        assert!(!r.processed); // backspace passes through to delete the space
        buf.pop(); // remove space from our buffer
        assert_eq!(String::from_utf8_lossy(&buf).as_ref(), "no");

        // Now add tone 's' (sắc) — engine should recognize we're still in "no"
        let r = engine.process(b's' as u32);
        assert!(r.processed, "Engine should process tone after backspace-restored state");
        pop_chars(&mut buf, r.backspaces);
        buf.extend_from_slice(&r.output);
        assert_eq!(String::from_utf8_lossy(&buf).as_ref(), "nó");
    }

    fn pop_chars(buf: &mut Vec<u8>, count: usize) {
        for _ in 0..count {
            let s = String::from_utf8_lossy(buf).to_string();
            let mut chars: Vec<char> = s.chars().collect();
            if !chars.is_empty() {
                chars.pop();
            }
            *buf = chars.iter().collect::<String>().into_bytes();
        }
    }

    #[test]
    fn test_telex_non_vietnamese_words() {
        let mut engine = Engine::new();
        engine.set_input_method(InputMethod::Telex);

        // English words with Telex tone keys should NOT get tones
        // 'x' is ngã in Telex, but "fi" is not valid Vietnamese
        assert_eq!(type_word(&mut engine, "fix"), "fix");
        // 'x' after "linu" — not valid Vietnamese
        assert_eq!(type_word(&mut engine, "linux"), "linux");
        // 'f' is huyền, 'x' is ngã — "fle" not valid Vietnamese
        assert_eq!(type_word(&mut engine, "flex"), "flex");
        // 'j' is nặng — "projec" not valid Vietnamese
        assert_eq!(type_word(&mut engine, "project"), "project");
        // 'w' should not produce 'ư' in non-Vietnamese context
        assert_eq!(type_word(&mut engine, "windows"), "windows");
        assert_eq!(type_word(&mut engine, "power"), "power");
        assert_eq!(type_word(&mut engine, "software"), "software");
        assert_eq!(type_word(&mut engine, "workflow"), "workflow");
        // ww cancels standalone ư → 'w', third w appends → "ww" (Telex double-key cancel)
        assert_eq!(type_word(&mut engine, "www"), "ww");
    }

    #[test]
    fn test_vni_tones() {
        let mut engine = Engine::new();
        engine.set_input_method(InputMethod::Vni);

        // 1 = sắc
        assert_eq!(type_word(&mut engine, "ba1"), "bá");
        // 2 = huyền
        assert_eq!(type_word(&mut engine, "ba2"), "bà");
    }

    #[test]
    fn test_vni_roof() {
        let mut engine = Engine::new();
        engine.set_input_method(InputMethod::Vni);

        // 6 = roof
        assert_eq!(type_word(&mut engine, "a6"), "â");
    }

    #[test]
    fn test_engine_reset() {
        let mut engine = Engine::new();
        engine.set_input_method(InputMethod::Telex);

        type_word(&mut engine, "xin");
        assert!(!engine.at_word_beginning());
        engine.reset();
        assert!(engine.at_word_beginning());
    }

    #[test]
    fn test_macro_table() {
        use phong_3_bao_tap_engine::macro_table::MacroTable;

        let mut table = MacroTable::new();
        table.add("btstrp", "bootstrap");
        assert_eq!(table.lookup("btstrp"), Some("bootstrap"));
        assert_eq!(table.lookup("BTSTRP"), Some("bootstrap")); // case-insensitive
        assert_eq!(table.lookup("missing"), None);

        table.remove("btstrp");
        assert_eq!(table.lookup("btstrp"), None);
    }

    #[test]
    fn test_macro_load_from_text() {
        use phong_3_bao_tap_engine::macro_table::MacroTable;

        let mut table = MacroTable::new();
        table.load_from_text("# comment\nhello\tworld\nfoo\tbar\n");
        assert_eq!(table.len(), 2);
        assert_eq!(table.lookup("hello"), Some("world"));
        assert_eq!(table.lookup("foo"), Some("bar"));
    }

    #[test]
    fn test_macro_capacity_2048_and_update_at_cap() {
        use phong_3_bao_tap_engine::macro_table::{MacroTable, MAX_MACRO_ENTRIES};

        assert_eq!(MAX_MACRO_ENTRIES, 2048);
        let mut table = MacroTable::new();
        for i in 0..2048 {
            assert!(table.add(&format!("k{i:04}"), &format!("val{i}")));
        }
        assert_eq!(table.len(), 2048);

        // Updating an existing key at full capacity must succeed
        assert!(table.add("K0000", "updated"));
        assert_eq!(table.lookup_lower("k0000"), Some("updated"));
        assert_eq!(table.len(), 2048);

        // Adding a 2049th distinct key must fail cleanly
        assert!(!table.add("k2048", "overflow"));
        assert_eq!(table.len(), 2048);
    }

    #[test]
    fn test_macro_evkey_import_export_and_encodings() {
        use phong_3_bao_tap_engine::macro_table::{decode_evkey_bytes, MacroTable};

        let sample = "\u{FEFF} <<Đây là dòng làm dấu Unicode, không được sửa hoặc xoá dòng này>> \r\n\
                      1m||một mình\r\n\
                      ảh||ảnh hưởng\r\n\
                      1M||MỘT MÌNH ĐÈ\r\n\
                      bad line without separator\r\n\
                      a.b||dot key\r\n\
                      a b||space key\r\n\
                      k||first\r\n\
                      \r\n";

        let mut table = MacroTable::new();
        let stats = table.load_from_evkey(sample);
        assert_eq!(stats.imported, 3);
        assert_eq!(stats.overwritten_duplicates, 1);
        assert_eq!(stats.skipped_malformed, 1);
        assert_eq!(stats.skipped_invalid_key, 2);
        assert_eq!(stats.dropped_capacity_limit, 0);
        assert_eq!(stats.dropped_key_too_long, 0);
        assert_eq!(table.lookup_lower("1m"), Some("MỘT MÌNH ĐÈ"));
        assert_eq!(table.lookup_lower("ảh"), Some("ảnh hưởng"));

        // Headerless + UTF-16 LE BOM round-trip
        let exported = table.to_evkey_text(true);
        let mut utf16_bytes = vec![0xFFu8, 0xFEu8];
        for u in exported.encode_utf16() {
            utf16_bytes.extend_from_slice(&u.to_le_bytes());
        }
        let decoded = decode_evkey_bytes(&utf16_bytes).unwrap();
        let mut table2 = MacroTable::new();
        let stats2 = table2.load_from_evkey(&decoded);
        assert_eq!(stats2.imported, 3);
        assert_eq!(table2.lookup_lower("ảh"), Some("ảnh hưởng"));

        // Headerless input keeps first entry
        let mut table3 = MacroTable::new();
        let stats3 = table3.load_from_evkey("ae||anh em\n");
        assert_eq!(stats3.imported, 1);
        assert_eq!(table3.lookup_lower("ae"), Some("anh em"));

        // Overlong key, key containing ||, add_validated, and value newline normalization
        let long_key = "a".repeat(257);
        let mut table4 = MacroTable::new();
        let stats4 = table4.load_from_evkey(&format!(
            "{long_key}||too long\na||b||c\n"
        ));
        assert_eq!(stats4.dropped_key_too_long, 1);
        assert_eq!(stats4.imported, 1);
        assert_eq!(table4.lookup_lower("a"), Some("b||c"));
        assert!(table4.add_validated("a||b", "x").is_err());
        assert!(table4.add_validated("a b", "x").is_err());
        assert_eq!(table4.add_validated("nl", "dòng 1\r\ndòng 2"), Ok(true));
        assert_eq!(table4.lookup_lower("nl"), Some("dòng 1 dòng 2"));

        // 2,050-entry EVKey import checks dropped_capacity_limit == 2
        let mut big_evkey = String::new();
        for i in 0..2050 {
            big_evkey.push_str(&format!("m{i:04}||val{i}\n"));
        }
        let mut table5 = MacroTable::new();
        let stats5 = table5.load_from_evkey(&big_evkey);
        assert_eq!(stats5.imported, 2048);
        assert_eq!(stats5.dropped_capacity_limit, 2);
        assert_eq!(table5.len(), 2048);

        // If d:\EvKey\evkmacro.txt is present locally, verify all 192 entries import cleanly
        let user_evkey = std::path::Path::new(r"d:\EvKey\evkmacro.txt");
        if let Ok(bytes) = std::fs::read(user_evkey) {
            let decoded = decode_evkey_bytes(&bytes).unwrap();
            let mut real_tbl = MacroTable::new();
            let real_stats = real_tbl.load_from_evkey(&decoded);
            assert_eq!(real_stats.imported, 192);
            assert_eq!(real_stats.skipped_malformed, 0);
            assert_eq!(real_stats.skipped_invalid_key, 0);
        }
    }

    #[test]
    fn test_vnlexi_tone_functions() {
        use phong_3_bao_tap_engine::vnlexi::{VnLexiName, std_vn_no_tone, get_tone};

        assert_eq!(std_vn_no_tone(VnLexiName::a1), VnLexiName::a);
        assert_eq!(std_vn_no_tone(VnLexiName::ar3), VnLexiName::ar);
        assert_eq!(get_tone(VnLexiName::a), 0);
        assert_eq!(get_tone(VnLexiName::a1), 1);
        assert_eq!(get_tone(VnLexiName::a5), 5);
    }

    #[test]
    fn test_vnlexi_case() {
        use phong_3_bao_tap_engine::vnlexi::VnLexiName;

        assert_eq!(VnLexiName::a.to_upper(), VnLexiName::A);
        assert_eq!(VnLexiName::A.to_lower(), VnLexiName::a);
        assert_eq!(VnLexiName::a.change_case(), VnLexiName::A);
    }

    #[test]
    fn test_input_method_switching() {
        let mut engine = Engine::new();

        engine.set_input_method(InputMethod::Telex);
        engine.set_input_method(InputMethod::SimpleTelex);
        engine.set_input_method(InputMethod::Vni);
        // Should not panic
    }

    // ==================== Charset Conversion Tests ====================

    use phong_3_bao_tap_engine::charset::{self, Charset};

    #[test]
    fn test_charset_from_name() {
        assert_eq!(Charset::from_name("UTF-8"), Some(Charset::Utf8));
        assert_eq!(Charset::from_name("tcvn3"), Some(Charset::Tcvn3));
        assert_eq!(Charset::from_name("VNI-WIN"), Some(Charset::VniWin));
        assert_eq!(Charset::from_name("VIQR"), Some(Charset::Viqr));
        assert_eq!(Charset::from_name("unknown"), None);
    }

    #[test]
    fn test_utf8_roundtrip_tcvn3() {
        let input = "Việt Nam";
        let encoded = charset::from_utf8(input, Charset::Tcvn3).unwrap();
        let decoded = charset::to_utf8(&encoded, Charset::Tcvn3).unwrap();
        assert_eq!(decoded, input);
    }

    #[test]
    fn test_utf8_roundtrip_viscii() {
        let input = "Việt Nam";
        let encoded = charset::from_utf8(input, Charset::Viscii).unwrap();
        let decoded = charset::to_utf8(&encoded, Charset::Viscii).unwrap();
        assert_eq!(decoded, input);
    }

    #[test]
    fn test_utf8_roundtrip_vni_win() {
        let input = "Việt Nam";
        let encoded = charset::from_utf8(input, Charset::VniWin).unwrap();
        let decoded = charset::to_utf8(&encoded, Charset::VniWin).unwrap();
        assert_eq!(decoded, input);
    }

    #[test]
    fn test_utf8_roundtrip_viqr() {
        let input = "Việt Nam";
        let encoded = charset::from_utf8(input, Charset::Viqr).unwrap();
        let decoded = charset::to_utf8(&encoded, Charset::Viqr).unwrap();
        assert_eq!(decoded, input);
    }

    #[test]
    fn test_utf8_to_viqr_encoding() {
        // "Đ" in VIQR is "DD"
        let encoded = charset::from_utf8("Đ", Charset::Viqr).unwrap();
        assert_eq!(std::str::from_utf8(&encoded).unwrap(), "DD");
    }

    #[test]
    fn test_charset_convert_tcvn3_to_viscii() {
        let input = "Việt Nam";
        let tcvn3 = charset::from_utf8(input, Charset::Tcvn3).unwrap();
        let viscii = charset::convert(&tcvn3, Charset::Tcvn3, Charset::Viscii).unwrap();
        let result = charset::to_utf8(&viscii, Charset::Viscii).unwrap();
        assert_eq!(result, input);
    }

    #[test]
    fn test_utf8_to_ncr_dec() {
        let encoded = charset::from_utf8("ệ", Charset::NcrDec).unwrap();
        let s = std::str::from_utf8(&encoded).unwrap();
        assert_eq!(s, "&#7879;"); // ệ = U+1EC7 = 7879 decimal
    }

    #[test]
    fn test_utf8_to_ncr_hex() {
        let encoded = charset::from_utf8("ệ", Charset::NcrHex).unwrap();
        let s = std::str::from_utf8(&encoded).unwrap();
        assert_eq!(s, "&#x1EC7;");
    }

    #[test]
    fn test_utf8_identity() {
        let input = "Xin chào Việt Nam";
        let result = charset::from_utf8(input, Charset::Utf8).unwrap();
        assert_eq!(std::str::from_utf8(&result).unwrap(), input);
    }

    #[test]
    fn test_ascii_passthrough() {
        let input = "Hello World 123";
        let encoded = charset::from_utf8(input, Charset::Tcvn3).unwrap();
        assert_eq!(std::str::from_utf8(&encoded).unwrap(), input);
    }

    #[test]
    fn test_tcvn3_decode_xin_chao() {
        // "xin chào các bạn" encoded in TCVN3, viewed as Latin-1: "xin chµo c¸c b¹n"
        // à = TCVN3 byte 0xB5, á = 0xB8, ạ = 0xB9
        let tcvn3_bytes: &[u8] = b"xin ch\xb5o c\xb8c b\xb9n";
        let result = charset::to_utf8(tcvn3_bytes, Charset::Tcvn3).unwrap();
        assert_eq!(result, "xin chào các bạn");
    }

    #[test]
    fn test_tcvn3_roundtrip_xin_chao() {
        let unicode = "xin chào các bạn";
        let encoded = charset::from_utf8(unicode, Charset::Tcvn3).unwrap();
        // Verify the expected TCVN3 bytes
        assert_eq!(encoded, b"xin ch\xb5o c\xb8c b\xb9n");
        let decoded = charset::to_utf8(&encoded, Charset::Tcvn3).unwrap();
        assert_eq!(decoded, unicode);
    }

    #[test]
    fn test_all_charsets_listed() {
        let all = Charset::all();
        assert_eq!(all.len(), 19);
    }

    #[test]
    fn test_telex_w_non_vn_guard() {
        let mut engine = Engine::new();
        engine.set_input_method(InputMethod::Telex);

        // "windows": ưin triggers auto_non_vn_restore → "win", then NonVn guard
        // prevents subsequent 'w' from creating standalone ư
        assert_eq!(type_word(&mut engine, "windows"), "windows");

        // "how" → "hơ" is CORRECT Telex: ow hooks o→ơ, and "hơ" is valid Vietnamese
        assert_eq!(type_word(&mut engine, "how"), "hơ");
        // "now" → "nơ" (valid Vietnamese = where)
        assert_eq!(type_word(&mut engine, "now"), "nơ");
        // "cow" → "cơ" (valid Vietnamese = rice/opportunity)
        assert_eq!(type_word(&mut engine, "cow"), "cơ");
    }

    fn setup_macro_engine() -> Engine {
        let mut engine = Engine::new();
        engine.set_input_method(InputMethod::Telex);
        engine.set_viet_mode(true);
        engine.options.auto_non_vn_restore = false;
        engine.options.macro_enabled = true;
        let entries = [
            ("k", "không"),
            ("bc", "báo cáo"),
            ("ae", "anh em"),
            ("1m", "một mình"),
            ("t2", "thứ hai"),
            ("t3", "thứ ba"),
            ("t4", "thứ tư"),
            ("t5", "thứ năm"),
            ("t6", "thứ sáu"),
            ("t7", "thứ bảy"),
            ("cđ", "cao đẳng"),
            ("gđ", "gia đình"),
            ("vđ", "vấn đề"),
            ("xđ", "xác định"),
            ("svđ", "sân vận động"),
            ("đc", "địa chỉ"),
            ("dc", "được"),
            ("ảh", "ảnh hưởng"),
            ("mãi2", "mãi mãi"),
            ("luôn2", "luôn luôn"),
            ("ves", "vệ sinh"),
            ("os", "Outsystems"),
            ("mess", "Messenger"),
            ("win", "windows"),
            ("đ2c2", "đường đường chính chính"),
            ("7bai", "thất bại"),
            ("vn", "Việt Nam"),
            ("ip", "iPhone"),
        ];
        for (k, v) in entries {
            assert!(engine.macro_table.add(k, v));
        }
        engine
    }

    #[test]
    fn test_macro_evkmacro_categories_and_english_mode() {
        let mut engine = setup_macro_engine();

        // Pure ASCII, digits, đ-keys vs ASCII d-keys, accented keys
        assert_eq!(type_word(&mut engine, "ae "), "anh em ");
        assert_eq!(type_word(&mut engine, "1m "), "một mình ");
        assert_eq!(type_word(&mut engine, "t2 "), "thứ hai ");
        assert_eq!(type_word(&mut engine, "t3 "), "thứ ba ");
        assert_eq!(type_word(&mut engine, "t4 "), "thứ tư ");
        assert_eq!(type_word(&mut engine, "t5 "), "thứ năm ");
        assert_eq!(type_word(&mut engine, "t6 "), "thứ sáu ");
        assert_eq!(type_word(&mut engine, "t7 "), "thứ bảy ");
        assert_eq!(type_word(&mut engine, "cdd "), "cao đẳng ");
        assert_eq!(type_word(&mut engine, "gdd "), "gia đình ");
        assert_eq!(type_word(&mut engine, "vdd "), "vấn đề ");
        assert_eq!(type_word(&mut engine, "xdd "), "xác định ");
        assert_eq!(type_word(&mut engine, "svdd "), "sân vận động ");
        assert_eq!(type_word(&mut engine, "ddc "), "địa chỉ ");
        assert_eq!(type_word(&mut engine, "dc "), "được ");
        assert_eq!(type_word(&mut engine, "arh "), "ảnh hưởng ");
        assert_eq!(type_word(&mut engine, "maix2 "), "mãi mãi ");
        assert_eq!(type_word(&mut engine, "luoon2 "), "luôn luôn ");
        assert_eq!(type_word(&mut engine, "wwin "), "windows ");

        // Telex tone-reverted keys vs valid Vietnamese words
        assert_eq!(type_word(&mut engine, "ves "), "vé ");
        assert_eq!(type_word(&mut engine, "vess "), "vệ sinh ");
        assert_eq!(type_word(&mut engine, "os "), "ó ");
        assert_eq!(type_word(&mut engine, "oss "), "Outsystems ");
        assert_eq!(type_word(&mut engine, "messs "), "Messenger ");

        // English mode (viet_key == false) must NEVER expand macros
        engine.set_viet_mode(false);
        assert_eq!(type_word(&mut engine, "ae "), "ae ");
        assert_eq!(type_word(&mut engine, "bc "), "bc ");
    }

    #[test]
    fn test_macro_capitalization_matrix() {
        let mut engine = setup_macro_engine();

        // 1-letter key
        assert_eq!(type_word(&mut engine, "k "), "không ");
        assert_eq!(type_word(&mut engine, "K "), "Không ");

        // 2+ letter keys
        assert_eq!(type_word(&mut engine, "bc "), "báo cáo ");
        assert_eq!(type_word(&mut engine, "Bc "), "Báo cáo ");
        assert_eq!(type_word(&mut engine, "BC "), "BÁO CÁO ");
        assert_eq!(type_word(&mut engine, "bC "), "BÁO CÁO ");

        // Digit-containing keys
        assert_eq!(type_word(&mut engine, "1m "), "một mình ");
        assert_eq!(type_word(&mut engine, "1M "), "MỘT MÌNH ");
        assert_eq!(type_word(&mut engine, "t2 "), "thứ hai ");
        assert_eq!(type_word(&mut engine, "T2 "), "Thứ hai ");
        assert_eq!(type_word(&mut engine, "maix2 "), "mãi mãi ");
        assert_eq!(type_word(&mut engine, "Maix2 "), "Mãi mãi ");
        assert_eq!(type_word(&mut engine, "dd2c2 "), "đường đường chính chính ");
        assert_eq!(type_word(&mut engine, "Dd2c2 "), "Đường đường chính chính ");
        assert_eq!(type_word(&mut engine, "7bai "), "thất bại ");
        assert_eq!(type_word(&mut engine, "7Bai "), "THẤT BẠI ");

        // đ-keys & mixed-case values
        assert_eq!(type_word(&mut engine, "ddc "), "địa chỉ ");
        assert_eq!(type_word(&mut engine, "Ddc "), "Địa chỉ ");
        assert_eq!(type_word(&mut engine, "DDC "), "ĐỊA CHỈ ");
        assert_eq!(type_word(&mut engine, "vn "), "Việt Nam ");
        assert_eq!(type_word(&mut engine, "Vn "), "Việt Nam ");
        assert_eq!(type_word(&mut engine, "VN "), "VIỆT NAM ");
        assert_eq!(type_word(&mut engine, "ip "), "iPhone ");
        assert_eq!(type_word(&mut engine, "Ip "), "IPhone ");
        assert_eq!(type_word(&mut engine, "IP "), "IPHONE ");
    }

    #[test]
    fn test_macro_triggers_hard_reset_and_multibyte_backspaces() {
        let mut engine = setup_macro_engine();

        // Punctuation triggers
        assert_eq!(type_word(&mut engine, "ae,"), "anh em,");
        assert_eq!(type_word(&mut engine, "ae."), "anh em.");
        assert_eq!(type_word(&mut engine, "ae?"), "anh em?");
        assert_eq!(type_word(&mut engine, "ae!"), "anh em!");

        // Telex MapChar '[' ']' '{' '}' produce ơ/ư/Ơ/Ư rather than triggering macros
        assert!(engine.macro_table.add("b", "bạn"));
        assert_eq!(type_word(&mut engine, "b["), "bơ");
        assert_eq!(type_word(&mut engine, "b]"), "bư");
        assert_eq!(type_word(&mut engine, "b{"), "bƠ");
        assert_eq!(type_word(&mut engine, "b}"), "bƯ");

        // Punctuation followed by Space must NOT walk backward across WordForm::Empty
        assert!(engine.macro_table.add("z.", "should_not_expand"));
        assert_eq!(type_word(&mut engine, "z. "), "z. ");

        // Enter (\r) and Tab (\t) expand macro WITHOUT emitting \r or \t in output
        for trigger in [0x0Du32, 0x09u32] {
            engine.reset();
            let _ = engine.process(b'a' as u32);
            let _ = engine.process(b'e' as u32);
            let res = engine.process(trigger);
            assert!(res.processed);
            assert_eq!(res.backspaces, 2);
            assert_eq!(String::from_utf8_lossy(&res.output), "anh em");
        }

        // Escape (0x1B) NEVER expands macro and performs hard reset
        engine.reset();
        let _ = engine.process(b'a' as u32);
        let _ = engine.process(b'e' as u32);
        let esc = engine.process(0x1B);
        assert!(!esc.processed);
        assert!(!engine.process_backspace().processed);

        // Non-macro Enter/Tab performs hard reset (backspace does NOT restore prior word)
        for trigger in [0x0Du32, 0x09u32] {
            engine.reset();
            let _ = engine.process(b'n' as u32);
            let _ = engine.process(b'o' as u32);
            let r = engine.process(trigger);
            assert!(!r.processed);
            let bs = engine.process_backspace();
            assert!(!bs.processed);
            // Typing 's' after Enter+Backspace must NOT apply sắc to "no"
            let after = engine.process(b's' as u32);
            assert!(!after.processed);
        }

        // Multi-byte backspaces_bytes accuracy for VNI-style 2-byte Vietnamese chars
        engine.reset();
        let _ = engine.process(b'a' as u32);
        let _ = engine.process(b'r' as u32);
        let _ = engine.process(b'h' as u32);
        let res_ah = engine.process(b' ' as u32);
        assert!(res_ah.processed);
        assert_eq!(res_ah.backspaces, 2);
        assert_eq!(res_ah.backspaces_bytes, 3); // 'ả' (2 bytes) + 'h' (1 byte)

        engine.reset();
        for b in b"maix2" {
            let _ = engine.process(*b as u32);
        }
        let res_mai2 = engine.process(b' ' as u32);
        assert!(res_mai2.processed);
        assert_eq!(res_mai2.backspaces, 4);
        assert_eq!(res_mai2.backspaces_bytes, 5); // 'm'(1) + 'ã'(2) + 'i'(1) + '2'(1)
    }

    #[test]
    fn test_macro_ctrl_bypass_one_shot_and_resets() {
        use phong_3_bao_tap_engine::ffi::{
            p3bt_engine_add_macro, p3bt_engine_free, p3bt_engine_new, p3bt_engine_process,
            p3bt_engine_set_input_method, p3bt_engine_set_options, p3bt_engine_set_viet_mode,
            p3bt_engine_suppress_macro,
        };
        use std::ffi::CString;

        let mut engine = setup_macro_engine();

        // Baseline: "vn " expands normally
        assert_eq!(type_word(&mut engine, "vn "), "Việt Nam ");

        // Space, punctuation ('.', ',') after suppress_macro_for_current_word() keep literal text
        for trigger in *b" .," {
            engine.reset();
            let _ = engine.process(b'V' as u32);
            let _ = engine.process(b'N' as u32);
            engine.suppress_macro_for_current_word();
            let res = engine.process(trigger as u32);
            assert!(!res.processed, "trigger {trigger} should not expand macro");

            // Next word expands normally (one-shot)
            assert_eq!(type_word(&mut engine, "vn "), "Việt Nam ");
        }

        // Enter (0x0D) and Tab (0x09) after suppress_macro_for_current_word() keep literal text
        for trigger in [0x0Du32, 0x09u32] {
            engine.reset();
            let _ = engine.process(b'V' as u32);
            let _ = engine.process(b'N' as u32);
            engine.suppress_macro_for_current_word();
            let res = engine.process(trigger);
            assert!(!res.processed);
            assert_eq!(type_word(&mut engine, "vn "), "Việt Nam ");
        }

        // Backspace + continued typing inside suppressed word stays suppressed until word break
        engine.reset();
        let _ = engine.process(b'v' as u32);
        let _ = engine.process(b'n' as u32);
        engine.suppress_macro_for_current_word();
        let _ = engine.process_backspace();
        let _ = engine.process(b'n' as u32);
        let res_after_bs = engine.process(b' ' as u32);
        assert!(!res_after_bs.processed);
        assert_eq!(type_word(&mut engine, "vn "), "Việt Nam ");

        // No-op when viet_mode == false (does not carry over when viet_mode is re-enabled)
        engine.reset();
        engine.set_viet_mode(false);
        let _ = engine.process(b'v' as u32);
        let _ = engine.process(b'n' as u32);
        engine.suppress_macro_for_current_word();
        engine.set_viet_mode(true);
        assert_eq!(type_word(&mut engine, "vn "), "Việt Nam ");

        // reset() and soft_reset() clear suppression
        engine.reset();
        let _ = engine.process(b'v' as u32);
        let _ = engine.process(b'n' as u32);
        engine.suppress_macro_for_current_word();
        engine.soft_reset();
        assert_eq!(type_word(&mut engine, "vn "), "Việt Nam ");

        // Punctuation (WordForm::Empty) followed by Ctrl tap must NOT suppress the next word
        engine.reset();
        let _ = engine.process(b'a' as u32);
        let _ = engine.process(b'.' as u32);
        engine.suppress_macro_for_current_word();
        assert_eq!(type_word(&mut engine, "vn "), "Việt Nam ");

        // C FFI: p3bt_engine_suppress_macro (including null safety)
        unsafe {
            p3bt_engine_suppress_macro(std::ptr::null_mut());
            let ptr = p3bt_engine_new();
            p3bt_engine_set_input_method(ptr, 0);
            p3bt_engine_set_viet_mode(ptr, 1);
            p3bt_engine_set_options(ptr, 1, 1, 1, 0, 1);
            let k = CString::new("vn").unwrap();
            let v = CString::new("Vietnam").unwrap();
            assert_eq!(p3bt_engine_add_macro(ptr, k.as_ptr(), v.as_ptr()), 1);

            let mut buf = [0u8; 64];
            let mut actual = 0usize;
            let mut backs = 0usize;
            let mut backs_bytes = 0usize;
            p3bt_engine_process(
                ptr,
                b'V' as u32,
                buf.as_mut_ptr(),
                buf.len(),
                &mut actual,
                &mut backs,
                &mut backs_bytes,
            );
            p3bt_engine_process(
                ptr,
                b'N' as u32,
                buf.as_mut_ptr(),
                buf.len(),
                &mut actual,
                &mut backs,
                &mut backs_bytes,
            );
            p3bt_engine_suppress_macro(ptr);
            let processed = p3bt_engine_process(
                ptr,
                b' ' as u32,
                buf.as_mut_ptr(),
                buf.len(),
                &mut actual,
                &mut backs,
                &mut backs_bytes,
            );
            assert_eq!(processed, 0);
            p3bt_engine_free(ptr);
        }
    }

    fn run_engine_bench(macro_count: usize, macro_enabled: bool, iters: usize) -> f64 {
        let mut engine = Engine::new();
        engine.set_input_method(InputMethod::Telex);
        engine.set_viet_mode(true);
        engine.options.macro_enabled = macro_enabled;
        for i in 0..macro_count {
            let key = format!("k{i:04}");
            let val = format!("giá trị {i}");
            assert!(engine.macro_table.add(&key, &val));
        }

        let words = [
            "tieengs ", "vieejt ", "dduwowcj ", "khong ", "k0001 ", "k0500 ", "k1023 ",
            "nguowif ", "thuowngf ", "xinchao ",
        ];
        let total_keys: usize = words.iter().map(|w| w.len()).sum::<usize>() * iters;

        for w in &words {
            for b in w.bytes() {
                let _ = engine.process(b as u32);
            }
            engine.reset();
        }

        let start = std::time::Instant::now();
        for _ in 0..iters {
            for w in &words {
                for b in w.bytes() {
                    let _ = std::hint::black_box(engine.process(b as u32));
                }
                engine.reset();
            }
        }
        start.elapsed().as_nanos() as f64 / (total_keys as f64)
    }

    #[test]
    fn bench_engine_process_latency() {
        let iters = 2000;
        let ns_0 = run_engine_bench(0, false, iters);
        let ns_1024_off = run_engine_bench(1024, false, iters);
        let ns_1024_on = run_engine_bench(1024, true, iters);
        let ns_2048_on = run_engine_bench(2048, true, iters);
        println!("dev_0_macros_ns_per_key={ns_0:.2}");
        println!("dev_1024_macros_off_ns_per_key={ns_1024_off:.2}");
        println!("dev_1024_macros_on_ns_per_key={ns_1024_on:.2}");
        println!("dev_2048_macros_on_ns_per_key={ns_2048_on:.2}");
        assert!(ns_0 > 0.0 && ns_2048_on > 0.0);
    }
}
