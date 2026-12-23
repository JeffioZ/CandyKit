use super::registry::*;
use super::*;
use candykit_core::i18n::MsgKey;

// ---- Public Scanner --------------------------------------------------------

pub(super) fn collect_appmodel_pkg_roots() -> Vec<(String, String)> {
    let mut pkg_roots = Vec::new();
    for full_name in enum_subkeys(HKEY_CURRENT_USER, APPMODEL_PACKAGES_KEY) {
        let p_rel = format!("{APPMODEL_PACKAGES_KEY}\\{full_name}");
        if let Some(root_folder) =
            crate::reg::read_sz(HKEY_CURRENT_USER, &p_rel, Some("PackageRootFolder"), true)
            && !root_folder.is_empty()
        {
            pkg_roots.push((full_name, root_folder));
        }
    }
    pkg_roots
}

pub(super) struct ScanCtx<'a> {
    lang: candykit_core::i18n::Lang,
    blocked_hkcu: &'a HashSet<String>,
    blocked_hklm: &'a HashSet<String>,
    pkg_roots: &'a [(String, String)],
    icon_cache: &'a mut HashMap<String, Option<cpui::Bitmap>>,
    seen_clsids: &'a mut BTreeMap<String, usize>,
    entries: &'a mut Vec<ManagedEntry>,
}

#[allow(clippy::too_many_arguments)]
pub(super) fn scan_classic_verbs_for_root(
    ctx: &mut ScanCtx<'_>,
    root_key: HKEY,
    prefix_name: &str,
    base_rel: &str,
    is_hklm: bool,
    class_root: &str,
    scene: SceneFilter,
    shared_note: &str,
) {
    let shell_rel = format!("{base_rel}\\{class_root}\\shell");
    for verb in enum_subkeys(root_key, &shell_rel) {
        if cat::is_candykit_owned_key(&verb) {
            continue;
        }
        let verb_rel = format!("{shell_rel}\\{verb}");
        let cmd_rel = format!("{verb_rel}\\command");
        let cmd = crate::reg::read_sz(root_key, &cmd_rel, None, true).unwrap_or_default();
        let icon_val =
            crate::reg::read_sz(root_key, &verb_rel, Some("Icon"), true).unwrap_or_default();
        let exe_path = extract_exe_from_command(&cmd).unwrap_or_default();
        let com_clsid = if exe_path.is_empty() {
            resolve_com_verb_clsid(root_key, &verb_rel, &cmd_rel).unwrap_or_default()
        } else {
            String::new()
        };
        let com_dll = if !com_clsid.is_empty() {
            clsid_inproc_dll(&com_clsid)
        } else {
            String::new()
        };
        let bin_path = if !exe_path.is_empty() {
            exe_path.as_str()
        } else {
            com_dll.as_str()
        };
        let pe = inspect::read_pe_version_info(bin_path);

        // 4-stage read-only display name resolution:
        // 1) MUIVerb / default via SHLoadIndirectString
        // 2) COMMON_ALIASES dictionary
        // 3) PE FileDescription / ProductName
        // 4) Raw registry key fallback
        let mui_raw =
            crate::reg::read_sz(root_key, &verb_rel, Some("MUIVerb"), true).unwrap_or_default();
        let def_raw = crate::reg::read_sz(root_key, &verb_rel, None, true).unwrap_or_default();
        let alias = cat::lookup_alias(&verb, bin_path, ctx.lang);
        let title = inspect::resolve_indirect_string(&mui_raw)
            .or_else(|| inspect::resolve_indirect_string(&def_raw))
            .or_else(|| alias.map(|(t, _)| t.to_string()))
            .or_else(|| (!pe.file_desc.is_empty()).then(|| pe.file_desc.clone()))
            .or_else(|| (!pe.product_name.is_empty()).then(|| pe.product_name.clone()))
            .unwrap_or_else(|| verb.clone());

        let disabled = value_exists(root_key, &verb_rel, "LegacyDisable")
            || value_exists(root_key, &verb_rel, "ProgrammaticAccessOnly")
            || value_exists(root_key, &verb_rel, "HideBasedOnVelocityId");
        let shift_only = !disabled && value_exists(root_key, &verb_rel, "Extended");
        let mode = if disabled {
            DisplayMode::Disabled
        } else if shift_only {
            DisplayMode::ShiftOnly
        } else {
            DisplayMode::Normal
        };
        let broken = if !cmd.is_empty() {
            is_path_broken(&cmd)
        } else {
            !com_dll.is_empty() && is_file_broken(&com_dll)
        };
        let builtin = cat::is_builtin_verb(&verb)
            || bin_path
                .to_ascii_lowercase()
                .contains("\\windows\\system32\\");

        let exe_name = Path::new(bin_path)
            .file_name()
            .map(|f| f.to_string_lossy().to_string())
            .filter(|s| !s.is_empty());
        let publisher = if builtin {
            "Microsoft Windows".into()
        } else if !pe.company_name.is_empty() {
            pe.company_name.clone()
        } else if let Some((_, pub_name)) = alias {
            pub_name.into()
        } else if let Some(exe) = exe_name {
            exe
        } else if is_hklm {
            candykit_core::i18n::get(ctx.lang, candykit_core::i18n::MsgKey::CtxmPubSystemReg).into()
        } else {
            candykit_core::i18n::get(ctx.lang, candykit_core::i18n::MsgKey::CtxmPubCurrentUser)
                .into()
        };

        let icon = if !icon_val.is_empty() {
            inspect::extract_icon_from_spec(&icon_val, ctx.icon_cache)
        } else {
            None
        }
        .or_else(|| {
            if !com_clsid.is_empty() {
                extract_clsid_icon(&com_clsid, &com_dll, &title, ctx.pkg_roots, ctx.icon_cache)
            } else {
                inspect::extract_icon_from_spec(bin_path, ctx.icon_cache)
            }
        });

        let (icon_light_glyph, icon_dark_glyph) = icon
            .as_ref()
            .map_or((false, false), inspect::classify_icon_luma);
        let target_path = if !cmd.is_empty() { cmd } else { com_dll };

        ctx.entries.push(ManagedEntry {
            id: format!("classic:{prefix_name}:{class_root}:{verb}"),
            title: title.clone(),
            default_title: title,
            raw_key: verb,
            file_desc: pe.file_desc,
            pkg_family: String::new(),
            icon,
            icon_light_glyph,
            icon_dark_glyph,
            kind: EntryKind::Classic,
            scenes: vec![scene],
            is_hklm,
            is_builtin: builtin,
            broken,
            supports_shift: true,
            publisher,
            clsid: com_clsid,
            reg_path: format!("{prefix_name}\\{verb_rel}"),
            delete_keys: vec![(is_hklm, verb_rel.clone())],
            subkey_rel: verb_rel,
            target_path,
            risk: if broken || !shared_note.is_empty() {
                RiskLevel::Medium
            } else {
                RiskLevel::Low
            },
            mode,
            default_mode: DisplayMode::Normal,
            shared_scope_note: shared_note.to_string(),
        });
    }
}

pub(super) fn scan_shellex_for_root(
    ctx: &mut ScanCtx<'_>,
    root_key: HKEY,
    base_rel: &str,
    handler_is_hklm: bool,
    class_root: &str,
    scene: SceneFilter,
    shared_note: &str,
) {
    let sx_rel = format!("{base_rel}\\{class_root}\\shellex\\ContextMenuHandlers");
    for handler in enum_subkeys(root_key, &sx_rel) {
        if cat::is_candykit_owned_key(&handler) {
            continue;
        }
        let h_rel = format!("{sx_rel}\\{handler}");
        let clsid = crate::reg::read_sz(root_key, &h_rel, None, true)
            .map(|s| s.trim().to_string())
            .filter(|s| !s.is_empty())
            .unwrap_or_else(|| handler.clone());
        if !clsid.starts_with('{') || !clsid.ends_with('}') {
            continue;
        }
        let upper = clsid.to_ascii_uppercase();
        if let Some(&existing_idx) = ctx.seen_clsids.get(&upper) {
            let e = &mut ctx.entries[existing_idx];
            if !e.scenes.contains(&scene) {
                e.scenes.push(scene);
                if e.scenes.len() > 1 {
                    e.risk = RiskLevel::Medium;
                }
            }
            let key_pair = (handler_is_hklm, h_rel);
            if !e.delete_keys.contains(&key_pair) {
                e.delete_keys.push(key_pair);
            }
            if e.shared_scope_note.is_empty() && !shared_note.is_empty() {
                e.shared_scope_note = shared_note.to_string();
            }
            continue;
        }
        let in_hklm_block = ctx.blocked_hklm.contains(&upper);
        let is_blocked = ctx.blocked_hkcu.contains(&upper) || in_hklm_block;
        let known = cat::lookup_clsid(&clsid);
        let dll = clsid_inproc_dll(&clsid);
        let pe = inspect::read_pe_version_info(&dll);
        let alias = cat::lookup_alias(&handler, &dll, ctx.lang);
        let title = if let Some(k) = known {
            k.title(ctx.lang).to_string()
        } else if let Some((t, _)) = alias {
            t.to_string()
        } else if !pe.file_desc.is_empty() {
            pe.file_desc.clone()
        } else if !pe.product_name.is_empty() {
            pe.product_name.clone()
        } else {
            handler.clone()
        };
        let publisher = known
            .map(|k| k.publisher.to_string())
            .or_else(|| (!pe.company_name.is_empty()).then(|| pe.company_name.clone()))
            .or_else(|| alias.map(|(_, p)| p.to_string()))
            .unwrap_or_else(|| {
                if dll.to_ascii_lowercase().contains("\\windows\\system32") {
                    "Microsoft Windows".into()
                } else {
                    crate::t_pub(MsgKey::CtxmPubComExt)
                }
            });
        let is_builtin = known.map(|k| k.is_builtin).unwrap_or_else(|| {
            publisher == "Microsoft Windows"
                || publisher.eq_ignore_ascii_case("Microsoft Corporation")
        });
        let icon = extract_clsid_icon(&clsid, &dll, &title, ctx.pkg_roots, ctx.icon_cache);
        let (icon_light_glyph, icon_dark_glyph) = icon
            .as_ref()
            .map_or((false, false), inspect::classify_icon_luma);
        let idx = ctx.entries.len();
        ctx.entries.push(ManagedEntry {
            id: format!("shellex:{upper}"),
            title: title.clone(),
            default_title: title,
            raw_key: handler.clone(),
            file_desc: pe.file_desc,
            pkg_family: String::new(),
            icon,
            icon_light_glyph,
            icon_dark_glyph,
            kind: EntryKind::ShellEx,
            scenes: vec![scene],
            is_hklm: in_hklm_block, // HKCU Blocked unless blocked in HKLM
            is_builtin,
            broken: !dll.is_empty() && is_file_broken(&dll),
            supports_shift: false,
            publisher,
            clsid: clsid.clone(),
            reg_path: format!("HKCR\\{class_root}\\shellex\\ContextMenuHandlers\\{handler}"),
            subkey_rel: clsid,
            delete_keys: vec![(handler_is_hklm, h_rel)],
            target_path: dll,
            risk: if !shared_note.is_empty() {
                RiskLevel::Medium
            } else {
                known.map_or(RiskLevel::Low, |k| k.risk)
            },
            mode: if is_blocked {
                DisplayMode::Disabled
            } else {
                DisplayMode::Normal
            },
            default_mode: DisplayMode::Normal,
            shared_scope_note: shared_note.to_string(),
        });
        ctx.seen_clsids.insert(upper, idx);
    }
}

pub fn scan_all(lang: candykit_core::i18n::Lang) -> Vec<ManagedEntry> {
    let (blocked_hkcu, blocked_hklm) = blocked_clsids();
    let mut entries = Vec::new();
    let mut seen_clsids: BTreeMap<String, usize> = BTreeMap::new();
    let mut icon_cache: HashMap<String, Option<cpui::Bitmap>> = HashMap::new();
    let pkg_roots = collect_appmodel_pkg_roots();

    // 1A. Dynamic Win11 Modern Menu entries via AppModel\Repository\Packages + AppxManifest.xml
    if crate::system::is_windows_11() {
        for item in inspect::scan_win11_modern_packages(&pkg_roots) {
            let upper = item.clsid.to_ascii_uppercase();
            if seen_clsids.contains_key(&upper) {
                continue;
            }
            let in_hklm_block = blocked_hklm.contains(&upper);
            let is_blocked = blocked_hkcu.contains(&upper) || in_hklm_block;
            let known = cat::lookup_clsid(&item.clsid);
            let title = if let Some(k) = known {
                k.title(lang).to_string()
            } else {
                item.title.clone()
            };
            let pe = inspect::read_pe_version_info(&item.target_path);
            let icon =
                inspect::extract_icon_from_spec(&item.target_path, &mut icon_cache).or_else(|| {
                    item.logo_path
                        .as_deref()
                        .and_then(|p| inspect::load_png_icon(p, &mut icon_cache))
                });
            let (icon_light_glyph, icon_dark_glyph) = icon
                .as_ref()
                .map_or((false, false), inspect::classify_icon_luma);
            let idx = entries.len();
            entries.push(ManagedEntry {
                id: format!("modern:{upper}"),
                title: title.clone(),
                default_title: title,
                raw_key: item.pkg_family.clone(),
                file_desc: pe.file_desc,
                pkg_family: item.pkg_family,
                icon,
                icon_light_glyph,
                icon_dark_glyph,
                kind: EntryKind::Modern,
                scenes: item.scenes,
                is_hklm: in_hklm_block,
                is_builtin: known.map_or(item.is_builtin, |k| k.is_builtin),
                broken: !item.target_path.is_empty() && is_file_broken(&item.target_path),
                supports_shift: false,
                publisher: if !item.publisher.is_empty() {
                    item.publisher
                } else {
                    known
                        .map(|k| k.publisher.to_string())
                        .unwrap_or_else(|| pe.company_name)
                },
                clsid: item.clsid.clone(),
                reg_path: if in_hklm_block {
                    format!("HKLM\\{BLOCKED_KEY}")
                } else {
                    format!("HKCU\\{BLOCKED_KEY}")
                },
                subkey_rel: item.clsid,
                delete_keys: Vec::new(),
                target_path: item.target_path,
                risk: known.map_or(RiskLevel::Low, |k| k.risk),
                mode: if is_blocked {
                    DisplayMode::Disabled
                } else {
                    DisplayMode::Normal
                },
                default_mode: DisplayMode::Normal,
                shared_scope_note: String::new(),
            });
            seen_clsids.insert(upper, idx);
        }
    }

    // 1B. Known Win11 Modern Menu entries fallback (present on this machine or already blocked)
    for known in cat::KNOWN_CLSIDS {
        if !known.is_modern {
            continue;
        }
        let upper = known.clsid.to_ascii_uppercase();
        if seen_clsids.contains_key(&upper) {
            continue;
        }
        let in_hklm_block = blocked_hklm.contains(&upper);
        let is_blocked = blocked_hkcu.contains(&upper) || in_hklm_block;
        if !is_blocked && !clsid_exists(known.clsid) {
            continue;
        }
        let title = known.title(lang);
        let dll = clsid_inproc_dll(known.clsid);
        let pe = inspect::read_pe_version_info(&dll);
        let icon = extract_clsid_icon(known.clsid, &dll, title, &pkg_roots, &mut icon_cache);
        let (icon_light_glyph, icon_dark_glyph) = icon
            .as_ref()
            .map_or((false, false), inspect::classify_icon_luma);
        let idx = entries.len();
        entries.push(ManagedEntry {
            id: format!("modern:{}", upper),
            title: title.to_string(),
            default_title: title.to_string(),
            raw_key: known.publisher.to_string(),
            file_desc: pe.file_desc,
            pkg_family: known.publisher.to_string(),
            icon,
            icon_light_glyph,
            icon_dark_glyph,
            kind: EntryKind::Modern,
            scenes: known.scenes.to_vec(),
            is_hklm: in_hklm_block,
            is_builtin: known.is_builtin,
            broken: !dll.is_empty() && is_file_broken(&dll),
            supports_shift: false,
            publisher: known.publisher.to_string(),
            clsid: known.clsid.to_string(),
            reg_path: if in_hklm_block {
                format!("HKLM\\{BLOCKED_KEY}")
            } else {
                format!("HKCU\\{BLOCKED_KEY}")
            },
            subkey_rel: known.clsid.to_string(),
            delete_keys: Vec::new(),
            target_path: if dll.is_empty() {
                known.publisher.to_string()
            } else {
                dll
            },
            risk: known.risk,
            mode: if is_blocked {
                DisplayMode::Disabled
            } else {
                DisplayMode::Normal
            },
            default_mode: DisplayMode::Normal,
            shared_scope_note: String::new(),
        });
        seen_clsids.insert(upper, idx);
    }

    // 2 & 3. Classic Static Verbs & COM Shell Extensions across 8 orthogonal roots
    {
        let mut ctx = ScanCtx {
            lang,
            blocked_hkcu: &blocked_hkcu,
            blocked_hklm: &blocked_hklm,
            pkg_roots: &pkg_roots,
            icon_cache: &mut icon_cache,
            seen_clsids: &mut seen_clsids,
            entries: &mut entries,
        };
        for (root_key, prefix_name, base_rel, is_hklm) in [
            (HKEY_CURRENT_USER, "HKCU", "Software\\Classes", false),
            (HKEY_LOCAL_MACHINE, "HKLM", "SOFTWARE\\Classes", true),
        ] {
            for (scene_root, scene) in cat::CLASSIC_SCENE_ROOTS {
                scan_classic_verbs_for_root(
                    &mut ctx,
                    root_key,
                    prefix_name,
                    base_rel,
                    is_hklm,
                    scene_root,
                    scene,
                    "",
                );
            }
        }
        for (root_key, base_rel, handler_is_hklm) in [
            (HKEY_CURRENT_USER, "Software\\Classes", false),
            (HKEY_LOCAL_MACHINE, "SOFTWARE\\Classes", true),
        ] {
            for (scene_root, scene) in cat::CLASSIC_SCENE_ROOTS {
                scan_shellex_for_root(
                    &mut ctx,
                    root_key,
                    base_rel,
                    handler_is_hklm,
                    scene_root,
                    scene,
                    "",
                );
            }
        }
    }

    // 4. SendTo user folder (`%APPDATA%\Microsoft\Windows\SendTo`)
    // Primary disable mechanism is in-place `FILE_ATTRIBUTE_HIDDEN` (matches
    // ContextMenuManager without polluting Explorer with a visible `_Disabled`
    // subfolder); legacy `_Disabled` items are still scanned for compatibility.
    if let Some(dir) = sendto_dir() {
        let localized = read_desktop_ini_localized_names(&dir);
        let mut seen_sendto: HashSet<String> = HashSet::new();
        for (folder, legacy_disabled) in [(dir.clone(), false), (dir.join("_Disabled"), true)] {
            if let Ok(read) = std::fs::read_dir(&folder) {
                for item in read.flatten() {
                    let path = item.path();
                    if !path.is_file() {
                        continue;
                    }
                    let Some(fname) = path.file_name().and_then(|s| s.to_str()) else {
                        continue;
                    };
                    if fname.eq_ignore_ascii_case("desktop.ini") {
                        continue;
                    }
                    let fname_lower = fname.to_ascii_lowercase();
                    if !seen_sendto.insert(fname_lower.clone()) {
                        continue;
                    }
                    let disabled = legacy_disabled || is_file_hidden(&path);
                    let title = localized.get(&fname_lower).cloned().unwrap_or_else(|| {
                        path.file_stem()
                            .and_then(|s| s.to_str())
                            .unwrap_or(fname)
                            .to_string()
                    });
                    let path_str = path.to_string_lossy().to_string();
                    let is_lnk = fname_lower.ends_with(".lnk");
                    let (lnk_target, lnk_desc) = if is_lnk {
                        read_lnk_metadata(&path).unwrap_or_default()
                    } else {
                        (String::new(), String::new())
                    };
                    let is_custom = is_lnk && lnk_desc.trim() == SENDTO_CUSTOM_MARKER;
                    let is_builtin =
                        !is_custom && is_builtin_sendto_file(&fname_lower, &lnk_target);
                    let broken = is_lnk && !lnk_target.is_empty() && is_file_broken(&lnk_target);
                    let pe = if !lnk_target.is_empty() && Path::new(&lnk_target).is_file() {
                        inspect::read_pe_version_info(&lnk_target)
                    } else {
                        inspect::PeVersionInfo::default()
                    };
                    let file_desc = if is_builtin {
                        candykit_core::i18n::get(
                            lang,
                            candykit_core::i18n::MsgKey::CtxmSendtoDescSystem,
                        )
                        .into()
                    } else if is_lnk && !lnk_target.is_empty() {
                        if Path::new(&lnk_target).is_dir() {
                            candykit_core::i18n::get(
                                lang,
                                candykit_core::i18n::MsgKey::CtxmSendtoDescFolder,
                            )
                            .into()
                        } else if !pe.file_desc.is_empty() {
                            pe.file_desc.clone()
                        } else {
                            candykit_core::i18n::get(
                                lang,
                                candykit_core::i18n::MsgKey::CtxmSendtoDescApp,
                            )
                            .into()
                        }
                    } else {
                        candykit_core::i18n::get(
                            lang,
                            candykit_core::i18n::MsgKey::CtxmSendtoDescShortcut,
                        )
                        .into()
                    };
                    let publisher = if is_builtin {
                        candykit_core::i18n::get(
                            lang,
                            candykit_core::i18n::MsgKey::CtxmPubWindowsDefault,
                        )
                        .into()
                    } else if is_custom {
                        candykit_core::i18n::get(
                            lang,
                            candykit_core::i18n::MsgKey::CtxmPubCandykitCustom,
                        )
                        .into()
                    } else if !pe.company_name.is_empty() {
                        pe.company_name.clone()
                    } else {
                        candykit_core::i18n::get(
                            lang,
                            candykit_core::i18n::MsgKey::CtxmPubThirdParty,
                        )
                        .into()
                    };
                    let icon =
                        inspect::extract_icon_from_spec(&path_str, &mut icon_cache).or_else(|| {
                            (!lnk_target.is_empty())
                                .then(|| {
                                    inspect::extract_icon_from_spec(&lnk_target, &mut icon_cache)
                                })
                                .flatten()
                        });
                    let (icon_light_glyph, icon_dark_glyph) = icon
                        .as_ref()
                        .map_or((false, false), inspect::classify_icon_luma);
                    entries.push(ManagedEntry {
                        id: format!("sendto:{fname_lower}"),
                        title: title.clone(),
                        default_title: title,
                        raw_key: fname.to_string(),
                        file_desc,
                        pkg_family: if is_custom {
                            "candykit_custom".into()
                        } else {
                            String::new()
                        },
                        icon,
                        icon_light_glyph,
                        icon_dark_glyph,
                        kind: EntryKind::SendTo,
                        scenes: vec![SceneFilter::SendTo],
                        is_hklm: false,
                        is_builtin,
                        broken,
                        supports_shift: false,
                        publisher,
                        clsid: String::new(),
                        reg_path: path_str.clone(),
                        subkey_rel: fname.to_string(),
                        delete_keys: Vec::new(),
                        target_path: if !lnk_target.is_empty() {
                            lnk_target
                        } else {
                            path_str
                        },
                        risk: if broken {
                            RiskLevel::Medium
                        } else {
                            RiskLevel::Low
                        },
                        mode: if disabled {
                            DisplayMode::Disabled
                        } else {
                            DisplayMode::Normal
                        },
                        default_mode: DisplayMode::Normal,
                        shared_scope_note: String::new(),
                    });
                }
            }
        }
    }

    // 5. ShellNew ("New" submenu) — scan `.ext` keys under both HKCU\Software\Classes
    // (CandyKit custom formats & user-level entries, zero UAC) and HKLM\SOFTWARE\Classes
    // (system & third-party entries). Checks `<ext>\ShellNew` and `<ext>\<ProgID>\ShellNew`.
    let mut shellnew_exts: Vec<String> = Vec::new();
    let mut seen_exts: BTreeSet<String> = BTreeSet::new();
    for ext in [
        ".txt", ".bmp", ".rtf", ".zip", ".lnk", ".docx", ".xlsx", ".pptx", ".rar", ".7z", ".md",
        ".json", ".ps1",
    ] {
        if seen_exts.insert(ext.to_string()) {
            shellnew_exts.push(ext.to_string());
        }
    }
    for (root, base) in [
        (HKEY_CURRENT_USER, "Software\\Classes"),
        (HKEY_LOCAL_MACHINE, "SOFTWARE\\Classes"),
    ] {
        for sub in enum_subkeys(root, base) {
            if sub.starts_with('.') && sub.len() <= 16 {
                let low = sub.to_ascii_lowercase();
                if seen_exts.insert(low.clone()) {
                    shellnew_exts.push(low);
                }
            }
        }
    }
    // Fast-check `<ext>\ShellNew` (HKCU first, then HKLM) before opening UserChoice/ProgId keys.
    for ext in &shellnew_exts {
        let ext = ext.as_str();
        let hkcu_parent = format!("Software\\Classes\\{ext}");
        let hkcu_active = format!("{hkcu_parent}\\ShellNew");
        let hkcu_disabled = format!("{hkcu_parent}\\ShellNew_CandyKitDisabled");
        let hklm_parent = format!("SOFTWARE\\Classes\\{ext}");
        let hklm_active = format!("{hklm_parent}\\ShellNew");
        let hklm_disabled = format!("{hklm_parent}\\ShellNew_CandyKitDisabled");
        let mut found: Option<(HKEY, bool, String, String, bool)> = None;
        if let Some(h) = open_key(HKEY_CURRENT_USER, &hkcu_active, false) {
            unsafe {
                let _ = RegCloseKey(h);
            }
            found = Some((HKEY_CURRENT_USER, false, hkcu_parent, hkcu_active, false));
        } else if let Some(h) = open_key(HKEY_CURRENT_USER, &hkcu_disabled, false) {
            unsafe {
                let _ = RegCloseKey(h);
            }
            found = Some((HKEY_CURRENT_USER, false, hkcu_parent, hkcu_disabled, true));
        } else if let Some(h) = open_key(HKEY_LOCAL_MACHINE, &hklm_active, false) {
            unsafe {
                let _ = RegCloseKey(h);
            }
            found = Some((
                HKEY_LOCAL_MACHINE,
                true,
                hklm_parent.clone(),
                hklm_active,
                false,
            ));
        } else if let Some(h) = open_key(HKEY_LOCAL_MACHINE, &hklm_disabled, false) {
            unsafe {
                let _ = RegCloseKey(h);
            }
            found = Some((
                HKEY_LOCAL_MACHINE,
                true,
                hklm_parent.clone(),
                hklm_disabled,
                true,
            ));
        }

        if found.is_none() {
            // Check nested `<ext>\<ProgID>\ShellNew` under HKLM\SOFTWARE\Classes:
            // read HKLM default ProgId directly (so an empty HKCU\Software\Classes\<ext>
            // never masks HKLM's ProgId like `.zip -> CompressedFolder`), plus any direct
            // subkey of `<ext>` (catches Office `.accdb`, `.docx`, `.xlsx`, `.pptx`, etc.).
            let mut candidate_subkeys: Vec<String> = Vec::new();
            let mut seen_sub: HashSet<String> = HashSet::new();
            let mut push_sub = |s: String| {
                let t = s.trim();
                if !t.is_empty()
                    && !t.eq_ignore_ascii_case("OpenWithProgids")
                    && !t.eq_ignore_ascii_case("OpenWithList")
                    && !t.eq_ignore_ascii_case("PersistentHandler")
                    && !t.eq_ignore_ascii_case("ShellEx")
                    && !t.eq_ignore_ascii_case("ShellNew")
                    && !t.eq_ignore_ascii_case("ShellNew_CandyKitDisabled")
                    && seen_sub.insert(t.to_ascii_lowercase())
                {
                    candidate_subkeys.push(t.to_string());
                }
            };
            if let Some(hklm_prog) =
                crate::reg::read_sz(HKEY_LOCAL_MACHINE, &hklm_parent, None, true)
            {
                push_sub(hklm_prog);
            }
            for sub in enum_subkeys(HKEY_LOCAL_MACHINE, &hklm_parent) {
                push_sub(sub);
            }
            for sub in &candidate_subkeys {
                let parent_rel = format!("{hklm_parent}\\{sub}");
                let active_rel = format!("{parent_rel}\\ShellNew");
                let disabled_rel = format!("{parent_rel}\\ShellNew_CandyKitDisabled");
                if let Some(h) = open_key(HKEY_LOCAL_MACHINE, &active_rel, false) {
                    unsafe {
                        let _ = RegCloseKey(h);
                    }
                    found = Some((HKEY_LOCAL_MACHINE, true, parent_rel, active_rel, false));
                    break;
                } else if let Some(h) = open_key(HKEY_LOCAL_MACHINE, &disabled_rel, false) {
                    unsafe {
                        let _ = RegCloseKey(h);
                    }
                    found = Some((HKEY_LOCAL_MACHINE, true, parent_rel, disabled_rel, true));
                    break;
                }
            }
        }
        let Some((found_root, found_is_hklm, parent_rel, found_rel, is_disabled)) = found else {
            continue;
        };
        let user_choice_key = format!(
            "Software\\Microsoft\\Windows\\CurrentVersion\\Explorer\\FileExts\\{ext}\\UserChoice"
        );
        let prog_id =
            crate::reg::read_sz(HKEY_CURRENT_USER, &user_choice_key, Some("ProgId"), true)
                .filter(|s| !s.is_empty())
                .or_else(|| crate::reg::read_sz(HKEY_LOCAL_MACHINE, &hklm_parent, None, true))
                .or_else(|| crate::reg::read_sz(HKEY_CLASSES_ROOT, ext, None, true))
                .unwrap_or_default();
        let is_custom = value_exists(found_root, &found_rel, "CandyKitCustom");
        let tpl_desc = if let Some(fname) =
            crate::reg::read_sz(found_root, &found_rel, Some("FileName"), true)
                .filter(|s| !s.is_empty())
        {
            candykit_core::i18n::format_key(
                lang,
                candykit_core::i18n::MsgKey::CtxmShellnewDescTemplate,
                &[&fname],
            )
        } else if value_exists(found_root, &found_rel, "Command") {
            candykit_core::i18n::get(lang, candykit_core::i18n::MsgKey::CtxmShellnewDescWizard)
                .into()
        } else if value_exists(found_root, &found_rel, "Data") {
            candykit_core::i18n::get(lang, candykit_core::i18n::MsgKey::CtxmShellnewDescHeader)
                .into()
        } else {
            candykit_core::i18n::get(lang, candykit_core::i18n::MsgKey::CtxmShellnewDescBlank)
                .into()
        };
        let custom_name = crate::reg::read_sz(found_root, &found_rel, Some("CandyKitLabel"), true)
            .filter(|s| !s.is_empty());
        let item_name = crate::reg::read_sz(found_root, &found_rel, Some("ItemName"), true)
            .and_then(|s| inspect::resolve_indirect_string(&s));
        let friendly = custom_name
            .or(item_name)
            .or_else(|| {
                if !prog_id.is_empty() {
                    crate::reg::read_sz(HKEY_CLASSES_ROOT, &prog_id, None, true)
                        .and_then(|s| inspect::resolve_indirect_string(&s))
                } else {
                    None
                }
            })
            .or_else(|| {
                crate::reg::read_sz(HKEY_LOCAL_MACHINE, &hklm_parent, None, true)
                    .filter(|s| !s.is_empty())
                    .and_then(|p| {
                        crate::reg::read_sz(
                            HKEY_LOCAL_MACHINE,
                            &format!("SOFTWARE\\Classes\\{p}"),
                            None,
                            true,
                        )
                    })
                    .and_then(|s| inspect::resolve_indirect_string(&s))
            });
        let title = friendly.unwrap_or_else(|| ext.to_string());
        let icon = inspect::extract_extension_icon(ext, &mut icon_cache);
        let (icon_light_glyph, icon_dark_glyph) = icon
            .as_ref()
            .map_or((false, false), inspect::classify_icon_luma);
        let is_builtin = default_shellnew_exts().contains(&ext);
        let hive_prefix = if found_is_hklm { "HKLM" } else { "HKCU" };
        entries.push(ManagedEntry {
            id: format!("shellnew:{ext}"),
            title: title.clone(),
            default_title: title,
            raw_key: ext.to_string(),
            file_desc: tpl_desc,
            pkg_family: if is_custom {
                "candykit_custom".into()
            } else {
                String::new()
            },
            icon,
            icon_light_glyph,
            icon_dark_glyph,
            kind: EntryKind::ShellNew,
            scenes: vec![SceneFilter::ShellNew],
            is_hklm: found_is_hklm,
            is_builtin,
            broken: false,
            supports_shift: false,
            publisher: if is_builtin {
                candykit_core::i18n::get(lang, candykit_core::i18n::MsgKey::CtxmPubWindowsDefault)
                    .into()
            } else if is_custom {
                candykit_core::i18n::get(lang, candykit_core::i18n::MsgKey::CtxmPubCandykitCustom)
                    .into()
            } else {
                candykit_core::i18n::get(lang, candykit_core::i18n::MsgKey::CtxmPubThirdParty)
                    .into()
            },
            clsid: String::new(),
            reg_path: format!("{hive_prefix}\\{found_rel}"),
            subkey_rel: parent_rel,
            delete_keys: Vec::new(),
            target_path: String::new(),
            risk: RiskLevel::Low,
            mode: if is_disabled {
                DisplayMode::Disabled
            } else {
                DisplayMode::Normal
            },
            default_mode: DisplayMode::Normal,
            shared_scope_note: String::new(),
        });
    }

    entries.sort_by(|a, b| {
        a.is_builtin
            .cmp(&b.is_builtin)
            .then_with(|| a.title.to_lowercase().cmp(&b.title.to_lowercase()))
    });
    entries
}

/// Normalizes a user-entered file extension (e.g. `"pdf"` or `".PDF"`) to `".pdf"`.
pub fn normalize_extension(raw: &str) -> Option<String> {
    let trimmed = raw.trim().to_ascii_lowercase();
    let ext = if trimmed.is_empty() {
        return None;
    } else if trimmed.starts_with('.') {
        trimmed
    } else {
        format!(".{trimmed}")
    };
    let valid = ext.len() >= 2
        && ext.len() <= 16
        && ext[1..]
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'_' | b'-' | b'+'));
    valid.then_some(ext)
}

/// On-demand scanner for context menu entries registered on a specific file extension
/// (`UserChoice\ProgId`, default `ProgId`, `SystemFileAssociations\<ext>`,
/// `SystemFileAssociations\<PerceivedType>`, and direct `<ext>\shell`).
pub fn scan_extension(ext_raw: &str, lang: candykit_core::i18n::Lang) -> Vec<ManagedEntry> {
    let Some(ext) = normalize_extension(ext_raw) else {
        return Vec::new();
    };
    let (blocked_hkcu, blocked_hklm) = blocked_clsids();
    let mut entries = Vec::new();
    let mut seen_clsids: BTreeMap<String, usize> = BTreeMap::new();
    let mut icon_cache: HashMap<String, Option<cpui::Bitmap>> = HashMap::new();
    let pkg_roots = collect_appmodel_pkg_roots();

    // Collect deduplicated `(class_root, shared_scope_note)` targets for `ext`.
    let mut roots: Vec<(String, String)> = Vec::new();
    let mut seen_roots: HashSet<String> = HashSet::new();
    let mut push_root = |root: String, shared: String| {
        if !root.is_empty() && seen_roots.insert(root.to_ascii_lowercase()) {
            roots.push((root, shared));
        }
    };

    push_root(format!("SystemFileAssociations\\{ext}"), String::new());
    push_root(ext.clone(), String::new());

    let user_choice_key = format!(
        "Software\\Microsoft\\Windows\\CurrentVersion\\Explorer\\FileExts\\{ext}\\UserChoice"
    );
    if let Some(prog_id) =
        crate::reg::read_sz(HKEY_CURRENT_USER, &user_choice_key, Some("ProgId"), true)
            .map(|s| s.trim().to_string())
            .filter(|s| !s.is_empty())
    {
        push_root(prog_id.clone(), prog_id);
    }
    let hklm_ext = format!("SOFTWARE\\Classes\\{ext}");
    if let Some(def_prog) = crate::reg::read_sz(HKEY_CLASSES_ROOT, &ext, None, true)
        .map(|s| s.trim().to_string())
        .filter(|s| !s.is_empty())
    {
        push_root(def_prog.clone(), def_prog);
    }
    if let Some(hklm_prog) = crate::reg::read_sz(HKEY_LOCAL_MACHINE, &hklm_ext, None, true)
        .map(|s| s.trim().to_string())
        .filter(|s| !s.is_empty())
    {
        push_root(hklm_prog.clone(), hklm_prog);
    }
    if let Some(perceived) =
        crate::reg::read_sz(HKEY_CLASSES_ROOT, &ext, Some("PerceivedType"), true)
            .or_else(|| {
                crate::reg::read_sz(HKEY_LOCAL_MACHINE, &hklm_ext, Some("PerceivedType"), true)
            })
            .map(|s| s.trim().to_string())
            .filter(|s| !s.is_empty())
    {
        let root = format!("SystemFileAssociations\\{perceived}");
        push_root(root.clone(), root);
    }

    {
        let mut ctx = ScanCtx {
            lang,
            blocked_hkcu: &blocked_hkcu,
            blocked_hklm: &blocked_hklm,
            pkg_roots: &pkg_roots,
            icon_cache: &mut icon_cache,
            seen_clsids: &mut seen_clsids,
            entries: &mut entries,
        };
        for (root_key, prefix_name, base_rel, is_hklm) in [
            (HKEY_CURRENT_USER, "HKCU", "Software\\Classes", false),
            (HKEY_LOCAL_MACHINE, "HKLM", "SOFTWARE\\Classes", true),
        ] {
            for (class_root, shared_note) in &roots {
                scan_classic_verbs_for_root(
                    &mut ctx,
                    root_key,
                    prefix_name,
                    base_rel,
                    is_hklm,
                    class_root,
                    SceneFilter::ByExtension,
                    shared_note,
                );
            }
        }
        for (root_key, base_rel, handler_is_hklm) in [
            (HKEY_CURRENT_USER, "Software\\Classes", false),
            (HKEY_LOCAL_MACHINE, "SOFTWARE\\Classes", true),
        ] {
            for (class_root, shared_note) in &roots {
                scan_shellex_for_root(
                    &mut ctx,
                    root_key,
                    base_rel,
                    handler_is_hklm,
                    class_root,
                    SceneFilter::ByExtension,
                    shared_note,
                );
            }
        }
    }

    entries.sort_by(|a, b| {
        a.is_builtin
            .cmp(&b.is_builtin)
            .then_with(|| a.title.to_lowercase().cmp(&b.title.to_lowercase()))
    });
    entries
}
