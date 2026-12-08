pub mod frecency;
pub mod pinyin_index;
pub mod ranker;

#[cfg(test)]
mod tests {
    use super::frecency::FrecencyStore;
    use super::pinyin_index::compile_search_keys;
    use super::ranker::AppRanker;
    use crate::apps::{AppEntry, AppSource, LaunchTarget};

    fn make_app(id: &str, name: &str, stem: &str, aliases: &[&str]) -> AppEntry {
        let al: Vec<String> = aliases.iter().map(|s| (*s).to_string()).collect();
        AppEntry {
            id: id.to_string(),
            name: name.to_string(),
            subtitle: "Test".to_string(),
            launch_target: LaunchTarget::Win32 {
                exe: format!(r"C:\Apps\{stem}.exe"),
                args: String::new(),
                work_dir: r"C:\Apps".to_string(),
                shortcut: None,
            },
            icon_key: id.to_string(),
            source: AppSource::StartMenu,
            source_priority: 95,
            search_keys: compile_search_keys(name, stem, &al),
        }
    }

    #[test]
    fn pinyin_prefix_initials_mixed_and_highlights() {
        let entries = vec![
            make_app("wx", "微信", "Weixin", &["WeChat"]),
            make_app("wx_helper", "微信文件传输助手", "WeixinHelper", &[]),
            make_app("wyyy", "网易云音乐", "cloudmusic", &[]),
            make_app("vsc", "Visual Studio Code", "Code", &[]),
        ];
        let mut ranker = AppRanker::new();
        let frec = FrecencyStore::default();

        // 1. Initials "wx" -> "微信" first + highlight (0, 2)
        let r1 = ranker.search(&entries, &frec, "wx", 10);
        assert_eq!(r1.items[0].id, "wx");
        assert_eq!(r1.items[0].match_ranges, vec![(0, 2)]);

        // 2. Mixed pinyin "weix" -> "微信" first
        let r2 = ranker.search(&entries, &frec, "weix", 10);
        assert_eq!(r2.items[0].id, "wx");
        assert_eq!(r2.items[0].match_ranges, vec![(0, 2)]);

        // 3. Direct Chinese "微信" -> "微信" before "微信文件传输助手"
        let r3 = ranker.search(&entries, &frec, "微信", 10);
        assert_eq!(r3.items[0].id, "wx");
        assert_eq!(r3.items[1].id, "wx_helper");

        // 4. Polyphone "乐" (yue/le): "wyyy" & "yy" & "yl" all find "网易云音乐"
        assert_eq!(
            ranker.search(&entries, &frec, "wyyy", 10).items[0].id,
            "wyyy"
        );
        assert_eq!(ranker.search(&entries, &frec, "yy", 10).items[0].id, "wyyy");
        assert_eq!(ranker.search(&entries, &frec, "yl", 10).items[0].id, "wyyy");

        // 5. English initials "vsc" -> "Visual Studio Code"
        let r5 = ranker.search(&entries, &frec, "vsc", 10);
        assert_eq!(r5.items[0].id, "vsc");
        assert!(!r5.items[0].match_ranges.is_empty());

        // 6. Short query "wx" must not falsely match cross-word "Windows Safety" or "SOLIDWORKS Rx 2025"
        let noisy = vec![
            make_app("wx", "微信", "Weixin", &["WeChat"]),
            make_app("sw", "SOLIDWORKS Rx 2025", "sldrx", &[]),
            make_app("winsec", "Windows 安全中心", "SecHealthUI", &[]),
            make_app("ubuntu", "Ubuntu24.04", "ubuntu", &[]),
        ];
        let r6 = ranker.search(&noisy, &frec, "wx", 10);
        assert_eq!(r6.items.len(), 1);
        assert_eq!(r6.items[0].id, "wx");
    }

    #[test]
    fn frecency_learns_query_affinity() {
        let entries = vec![
            make_app("word", "Word", "WINWORD", &[]),
            make_app("wx", "微信", "Weixin", &[]),
        ];
        let mut ranker = AppRanker::new();
        let mut frec = FrecencyStore::default();

        // Before learning: "w" matches "Word" prefix (860) ahead of "微信" initials (780)
        let before = ranker.search(&entries, &frec, "w", 10);
        assert_eq!(before.items[0].id, "word");

        // User picks "微信" twice when typing "w"
        frec.record_launch("wx", "w");
        frec.record_launch("wx", "w");

        let after = ranker.search(&entries, &frec, "w", 10);
        assert_eq!(after.items[0].id, "wx");
    }
}
