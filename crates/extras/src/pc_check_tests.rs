use super::*;

fn steam_row(min: &str, rec: &str) -> Requirement {
    Requirement {
        title: "Windows".into(),
        minimum: min.into(),
        recommended: rec.into(),
    }
}

fn pc(memory_gib: u64, cpu: &str, gpu: &str) -> ThisPc {
    ThisPc {
        // What a machine sold with this much reports.
        memory_bytes: memory_gib * 1024 * 1024 * 1024 - 300 * 1024 * 1024,
        cpu: cpu.into(),
        cpu_threads: 12,
        gpus: vec![gpu.into()],
    }
}

#[test]
fn reads_memory_amounts_in_any_language() {
    assert_eq!(memory_mib("8 GB RAM"), Some(8192));
    assert_eq!(memory_mib("16GB"), Some(16384));
    assert_eq!(memory_mib("4096 MB RAM"), Some(4096));
    assert_eq!(memory_mib("8 Go de mémoire vive"), Some(8192));
    assert_eq!(memory_mib("8 ГБ ОЗУ"), Some(8192));
    assert_eq!(memory_mib("1,5 GB"), Some(1536));
    assert_eq!(memory_mib("lots"), None);
}

#[test]
fn model_numbers_stand_apart_from_family_letters() {
    assert_eq!(words("GTX1060 6GB"), "gtx 1060 6 gb");
    assert_eq!(words("RTX 4060Ti"), "rtx 4060 ti");
    assert_eq!(
        words("Intel(R) Core(TM) i5-4460"),
        "intel r core tm i5 4460"
    );
    assert_eq!(words("Radeon 780M"), "radeon 780m");
    assert_eq!(words("Intel UHD Graphics 620"), "intel uhd 620");
    assert_eq!(gpu_score("Intel UHD Graphics 620"), Some(9));
}

#[test]
fn ranks_cards_and_processors_roughly() {
    assert!(gpu_score("NVIDIA GeForce GTX 960").unwrap() < gpu_score("GTX1070").unwrap());
    assert_eq!(gpu_score("GA104 [GeForce RTX 3070]"), Some(223));
    assert!(gpu_score("RTX 4060 Ti").unwrap() > gpu_score("RTX 4060").unwrap());
    assert!(gpu_score("GeForce RTX 3070 Laptop GPU").unwrap() < 223);
    assert_eq!(gpu_score("Navi 22 [Radeon RX 6700 XT]"), Some(190));
    assert_eq!(gpu_score("Apple M2"), None);
    assert_eq!(gpu_score("DirectX 11 compatible card"), None);
    assert!(
        cpu_score("Intel Core i5-4460").unwrap()
            < cpu_score("Intel(R) Core(TM) i7-8700K CPU").unwrap()
    );
    assert!(
        cpu_score("AMD Ryzen 5 1600").unwrap() < cpu_score("AMD Ryzen 7 5800X3D 8-Core").unwrap()
    );
    assert!(cpu_score("Intel Core i9-13900K").unwrap() > cpu_score("Ryzen 5 3600").unwrap());
    assert!(cpu_score("AMD FX-8350").unwrap() < cpu_score("i5-4460").unwrap());
    assert_eq!(cpu_score("Apple M2 Pro"), None);
}

#[test]
fn ranks_modern_gpus_slash_pci_ids_core_ultra_and_handhelds() {
    // Exact Vulkan RADV device name for RX 9070 XT.
    assert_eq!(gpu_score("AMD Radeon RX 9070 XT (RADV GFX1201)"), Some(310));
    assert_eq!(
        clean_gpu_name("AMD Radeon RX 9070 XT (RADV GFX1201)"),
        "AMD Radeon RX 9070 XT"
    );
    // Ambiguous Linux lspci multi-SKU string uses conservative floor (9070 GRE = 275).
    assert_eq!(
        gpu_score("Navi 48 [Radeon RX 9070/9070 XT/9070 GRE]"),
        Some(275)
    );
    assert_eq!(
        gpu_score("Navi 31 [Radeon RX 7900 XT/7900 XTX/7900 GRE]"),
        Some(260)
    );
    // Software renderers are never scored as hardware GPUs.
    assert_eq!(gpu_score("llvmpipe (LLVM 22.1.8, 256 bits)"), None);
    assert!(is_software_gpu("llvmpipe (LLVM 22.1.8, 256 bits)"));
    assert!(!is_software_gpu("AMD Radeon RX 9070 XT (RADV GFX1201)"));

    // Modern CPUs: Core Ultra with (TM), Ryzen Z1 Extreme, Steam Deck APU, X3D bonus.
    assert!(
        cpu_score("Intel(R) Core(TM) Ultra 7 265K").unwrap()
            > cpu_score("Intel(R) Core(TM) i5-14600K").unwrap()
    );
    assert!(
        cpu_score("AMD Ryzen 7 9800X3D 8-Core Processor").unwrap()
            > cpu_score("AMD Ryzen 7 9700X").unwrap()
    );
    assert!(cpu_score("AMD Ryzen Z1 Extreme").is_some());
    assert!(cpu_score("AMD Custom APU 0405").is_some());
    assert!(gpu_score("AMD Custom GPU 0405 (RADV VANGOGH)").is_some());
}

#[test]
fn picks_best_hardware_gpu_over_igpu_or_software_renderer() {
    let rows = [steam_row(
        "Memory: 6 GB RAM\nGraphics: NVIDIA GeForce GTX 660 2GB / AMD Radeon HD 7850 2GB\nProcessor: Intel Core i3-8100",
        "Memory: 8 GB RAM\nGraphics: NVIDIA GeForce GTX 1060 3GB / AMD Radeon RX 580\nProcessor: Intel Core i5-8400",
    )];
    let hybrid = ThisPc {
        memory_bytes: 32 * 1024 * 1024 * 1024 - 600 * 1024 * 1024,
        cpu: "Intel(R) Core(TM) i5-14600K".into(),
        cpu_threads: 20,
        gpus: vec![
            "llvmpipe (LLVM 22.1.8, 256 bits)".into(),
            "Intel UHD Graphics 770".into(),
            "AMD Radeon RX 9070 XT (RADV GFX1201)".into(),
        ],
    };
    let res = check(&rows, &hybrid).unwrap();
    assert_eq!(res.verdict, Verdict::Recommended);
    assert!(!res.partial);
    let gpu = res
        .parts
        .iter()
        .find(|p| p.kind == PartKind::Graphics)
        .unwrap();
    assert_eq!(gpu.have.as_deref(), Some("AMD Radeon RX 9070 XT"));
    assert_eq!(gpu.at_recommended, Fit::Meets);
}

#[test]
fn compares_a_steam_page_with_this_computer() {
    let rows = [
        steam_row(
            "Minimum:\nOS: Windows 10\nProcessor: Intel Core i5-4460 or AMD FX-6300\nMemory: 8 GB RAM\nGraphics: NVIDIA GeForce GTX 960 2GB / AMD Radeon R9 280\nStorage: 50 GB available space",
            "Recommended:\nProcessor: Intel Core i7-8700K / AMD Ryzen 5 3600X\nMemory: 16 GB RAM\nGraphics: NVIDIA GeForce RTX 2070 / AMD Radeon RX 5700 XT",
        ),
        Requirement {
            title: "Linux".into(),
            minimum: "Memory: 64 GB RAM".into(),
            recommended: String::new(),
        },
    ];
    let strong = check(&rows, &pc(16, "AMD Ryzen 7 5800X3D", "RTX 3070")).unwrap();
    assert_eq!(strong.system.as_deref(), Some("Windows"));
    assert_eq!(strong.verdict, Verdict::Recommended);
    assert!(!strong.partial);
    let kinds: Vec<PartKind> = strong.parts.iter().map(|p| p.kind).collect();
    assert_eq!(
        kinds,
        [PartKind::Memory, PartKind::Graphics, PartKind::Processor]
    );

    let middle = check(&rows, &pc(8, "Intel Core i5-6600K", "GeForce GTX 1060 6GB")).unwrap();
    assert_eq!(middle.verdict, Verdict::Minimum);

    let weak = check(&rows, &pc(4, "Intel Core i5-6600K", "GTX 1060")).unwrap();
    assert_eq!(weak.verdict, Verdict::Below);
    assert_eq!(weak.parts[0].at_minimum, Fit::Short);
}

#[test]
fn says_when_it_cannot_tell() {
    let rows = [steam_row(
        "Processor: 2 GHz dual core\nGraphics: DirectX 11 card with 1 GB",
        "",
    )];
    let mac = ThisPc {
        memory_bytes: 0,
        cpu: "Apple M2".into(),
        cpu_threads: 8,
        gpus: Vec::new(),
    };
    let answer = check(&rows, &mac).unwrap();
    assert_eq!(answer.verdict, Verdict::Unknown);
    assert!(answer.partial);
    // Memory known, the rest not: the answer is partial.
    let rows = [steam_row("Memory: 4 GB RAM\nGraphics: some card", "")];
    let answer = check(&rows, &pc(16, "Apple M2", "Apple M2")).unwrap();
    assert_eq!(answer.verdict, Verdict::Minimum);
    assert!(answer.partial);
    // No part named: nothing to say.
    assert!(check(&[steam_row("Storage: 4 GB", "")], &pc(16, "", "")).is_none());
}

#[test]
fn reads_per_part_rows_in_other_languages() {
    // Epic and GOG give one row per part; Steam sends the interface
    // language.
    let rows = [
        Requirement {
            title: "Arbeitsspeicher".into(),
            minimum: "8 GB".into(),
            recommended: "16 GB".into(),
        },
        Requirement {
            title: "Grafikkarte".into(),
            minimum: "GeForce GTX 1050 Ti".into(),
            recommended: "GeForce RTX 2060".into(),
        },
        Requirement {
            title: "Programm".into(),
            minimum: "8 GB".into(),
            recommended: String::new(),
        },
    ];
    let answer = check(&rows, &pc(8, "Ryzen 5 3600", "Radeon RX 580")).unwrap();
    assert_eq!(answer.parts.len(), 2);
    assert_eq!(answer.verdict, Verdict::Minimum);
    assert_eq!(answer.parts[1].at_recommended, Fit::Short);
}

#[test]
fn memory_tolerance_allows_igpu_uma_carveout_without_passing_lower_tiers() {
    let rec_32 = [steam_row("Memory: 16 GB RAM", "Memory: 32 GB RAM")];
    let pc_mem = |gib: u64| ThisPc {
        memory_bytes: gib * 1024 * 1024 * 1024,
        cpu: "AMD Ryzen 7 7800X3D".into(),
        cpu_threads: 16,
        gpus: vec!["AMD Radeon RX 7800 XT".into()],
    };

    // 32 GB kit with ~2 GiB AM5 iGPU UMA carve-out (~30 GiB usable) passes 32 GB.
    let res_30 = check(&rec_32, &pc_mem(30)).unwrap();
    assert_eq!(res_30.parts[0].at_recommended, Fit::Meets);
    assert_eq!(res_30.verdict, Verdict::Recommended);

    // Lower standard tiers still fail cleanly.
    let res_24 = check(&rec_32, &pc_mem(24)).unwrap();
    assert_eq!(res_24.parts[0].at_recommended, Fit::Short);

    let rec_16 = [steam_row("Memory: 8 GB RAM", "Memory: 16 GB RAM")];
    assert_eq!(
        check(&rec_16, &pc_mem(12)).unwrap().parts[0].at_recommended,
        Fit::Short
    );

    let rec_8 = [steam_row("Memory: 4 GB RAM", "Memory: 8 GB RAM")];
    assert_eq!(
        check(&rec_8, &pc_mem(6)).unwrap().parts[0].at_recommended,
        Fit::Short
    );

    let rec_64 = [steam_row("Memory: 32 GB RAM", "Memory: 64 GB RAM")];
    assert_eq!(
        check(&rec_64, &pc_mem(48)).unwrap().parts[0].at_recommended,
        Fit::Short
    );
}

#[test]
fn multi_sku_pci_fallback_reports_unknown_instead_of_false_short() {
    assert_eq!(
        gpu_score_range("Navi 32 [Radeon RX 7700 XT / 7800 XT]"),
        Some((220, 250))
    );
    assert_eq!(
        gpu_score("Navi 32 [Radeon RX 7700 XT / 7800 XT]"),
        Some(220)
    );

    let rows = [steam_row(
        "Graphics: AMD Radeon RX 5700 XT",
        "Graphics: AMD Radeon RX 7800 XT",
    )];
    let grouped_pc = pc(
        32,
        "AMD Ryzen 7 7800X3D",
        "Navi 32 [Radeon RX 7700 XT / 7800 XT]",
    );
    let res = check(&rows, &grouped_pc).unwrap();
    let gpu = res
        .parts
        .iter()
        .find(|p| p.kind == PartKind::Graphics)
        .unwrap();
    assert_eq!(gpu.at_minimum, Fit::Meets);
    assert_eq!(gpu.at_recommended, Fit::Unknown);
    assert!(res.partial);

    // Clearly above the whole SKU range is still Fit::Short.
    let too_high = [steam_row("", "Graphics: NVIDIA GeForce RTX 4090")];
    let res_high = check(&too_high, &grouped_pc).unwrap();
    assert_eq!(res_high.parts[0].at_recommended, Fit::Short);

    // Exact Vulkan/amdgpu.ids entry beats ambiguous grouped pci.ids entry for same GPU.
    let exact_and_grouped = ThisPc {
        memory_bytes: 30 * 1024 * 1024 * 1024,
        cpu: "AMD Ryzen 7 7800X3D".into(),
        cpu_threads: 16,
        gpus: vec![
            "AMD Radeon RX 7700 XT (RADV NAVI32)".into(),
            "Navi 32 [Radeon RX 7700 XT / 7800 XT]".into(),
        ],
    };
    let res_exact = check(&rows, &exact_and_grouped).unwrap();
    assert_eq!(res_exact.parts[0].at_recommended, Fit::Short);
}

#[test]
fn needed_score_splits_uppercase_alternative_conjunctions() {
    let rows = [steam_row(
        "Graphics: NVIDIA GeForce GTX 1060 OR AMD Radeon RX 580",
        "Graphics: NVIDIA GeForce RTX 4070 OR AMD Radeon RX 7800 XT",
    )];
    let rx7800 = pc(32, "AMD Ryzen 7 7800X3D", "AMD Radeon RX 7800 XT");
    let res = check(&rows, &rx7800).unwrap();
    assert_eq!(res.parts[0].at_minimum, Fit::Meets);
    assert_eq!(res.parts[0].at_recommended, Fit::Meets);
    assert_eq!(res.verdict, Verdict::Recommended);

    assert_eq!(
        needed_score("RTX 4070 ODER RX 7800 XT", gpu_score),
        Some(250)
    );
    assert_eq!(needed_score("RTX 4070 OU RX 7800 XT", gpu_score), Some(250));
    assert_eq!(needed_score("RTX 4070 O RX 7800 XT", gpu_score), Some(250));
}
