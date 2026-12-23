use super::*;
use candykit_core::i18n::MsgKey;

// ---- Desired-key computation ---------------------------------------------

/// Icon reference for a rule: explicit override, the target program's own
/// icon for exe/dll/ico targets, the console icon for scripts, our app icon
/// otherwise.
pub(super) fn rule_icon(rule: &core_ctx::CtxRule, app_icon: &str) -> String {
    if !rule.icon.is_empty() {
        return rule.icon.clone();
    }
    let cleaned = rule.command.trim().trim_matches('"');
    let target = cleaned.to_ascii_lowercase();
    if target.ends_with(".exe") || target.ends_with(".dll") || target.ends_with(".ico") {
        return format!("{cleaned},0");
    }
    if (target.ends_with(".bat") || target.ends_with(".cmd"))
        && let Ok(root) = std::env::var("SystemRoot")
    {
        return format!("{root}\\System32\\cmd.exe,0");
    }
    app_icon.to_string()
}

#[derive(Clone, Copy, Default)]
pub(super) struct EnhFlags {
    pub(super) copy_content: bool,
    pub(super) file_hash: bool,
    pub(super) perm_delete: bool,
    pub(super) open_terminal: bool,
    pub(super) open_admin_terminal: bool,
    pub(super) take_ownership: bool,
    pub(super) toggle_hidden: bool,
    pub(super) reg_dll: bool,
    pub(super) unblock: bool,
    pub(super) copy_tree: bool,
}

impl EnhFlags {
    fn any(self) -> bool {
        self.copy_content
            || self.file_hash
            || self.perm_delete
            || self.open_terminal
            || self.open_admin_terminal
            || self.take_ownership
            || self.toggle_hidden
            || self.reg_dll
            || self.unblock
            || self.copy_tree
    }
}

/// Builds the complete desired tree, including its empty container keys.
pub(super) fn desired_entries() -> Result<BTreeMap<String, ValueMap>, String> {
    if crate::runtime::CTX_SYNC_BLOCKED.load(std::sync::atomic::Ordering::SeqCst)
        || crate::runtime::config_load_failed()
    {
        return Err(crate::t_pub(MsgKey::CtxConfigBlocked));
    }
    let (enabled, copy, submenu, grouped, enh) = crate::runtime::config_app()
        .as_ref()
        .map(|c| {
            (
                c.ctx.enabled,
                c.ctx.copy.enabled,
                c.ctx.rules_submenu,
                c.ctx.grouped,
                EnhFlags {
                    copy_content: c.ctx.enhance.copy_content,
                    file_hash: c.ctx.enhance.file_hash,
                    perm_delete: c.ctx.enhance.perm_delete,
                    open_terminal: c.ctx.enhance.open_terminal,
                    open_admin_terminal: c.ctx.enhance.open_admin_terminal,
                    take_ownership: c.ctx.enhance.take_ownership,
                    toggle_hidden: c.ctx.enhance.toggle_hidden,
                    reg_dll: c.ctx.enhance.reg_dll,
                    unblock: c.ctx.enhance.unblock,
                    copy_tree: c.ctx.enhance.copy_tree,
                },
            )
        })
        .ok_or_else(|| crate::t_pub(MsgKey::CtxConfigBlocked))?;
    let exe = std::env::current_exe()
        .map(|p| p.to_string_lossy().into_owned())
        .unwrap_or_default();
    // A valid explicit off state must still remove registrations even if
    // unused rules are malformed. Never infer off from startup defaults.
    let rules = if enabled {
        let app =
            crate::runtime::config_app().ok_or_else(|| crate::t_pub(MsgKey::CtxConfigBlocked))?;
        core_ctx::prepare_rules(app.ctx.rules).0
    } else {
        Vec::new()
    };
    if exe.is_empty() {
        return Err(crate::t_pub(MsgKey::CtxConfigBlocked));
    }
    let mut desired = if grouped {
        build_grouped_entries(enabled, copy, &exe, &rules)
    } else {
        build_entries(enabled, copy, submenu, &exe, &rules)
    };
    if enabled && enh.any() {
        append_enhancements(&mut desired, grouped, &exe, enh);
    }
    Ok(desired)
}

pub(super) struct EnhVerbSpec<'a> {
    root: &'a str,
    order: usize,
    action: &'a str,
    title: String,
    applies_to: Option<&'a str>,
    uac_shield: bool,
}

pub(super) fn ensure_group_root(
    desired: &mut BTreeMap<String, ValueMap>,
    root: &str,
    exe: &str,
    applies_to: Option<&str>,
) -> String {
    let group_verb = format!("{CLASSES}\\{root}\\shell\\{GROUP_VERB}");
    let container = format!("{CLASSES}\\{root}\\{GROUP_MENU_KEY}");
    let menu = format!("{container}\\shell");
    if !desired.contains_key(&group_verb) {
        let mut values = ValueMap::new();
        text_value(&mut values, None, "CandyKit");
        text_value(&mut values, Some("Icon"), format!("{exe},-1"));
        text_value(&mut values, Some("MultiSelectModel"), "Single");
        text_value(
            &mut values,
            Some("ExtendedSubCommandsKey"),
            format!("{root}\\{GROUP_MENU_KEY}"),
        );
        if let Some(aqs) = applies_to {
            text_value(&mut values, Some("AppliesTo"), format!("({aqs})"));
        }
        desired.insert(group_verb, values);
        desired.insert(container, ValueMap::new());
        desired.insert(menu.clone(), ValueMap::new());
    } else if let Some(parent) = desired.get_mut(&group_verb) {
        match applies_to {
            None => {
                parent.remove(&Some("AppliesTo".into()));
            }
            Some(aqs) => {
                if let Some(RegistryValue::Text(existing)) = parent.get(&Some("AppliesTo".into())) {
                    let combined = format!("{existing} OR ({aqs})");
                    text_value(parent, Some("AppliesTo"), combined);
                }
            }
        }
    }
    menu
}

pub(super) fn insert_enh_verb(
    desired: &mut BTreeMap<String, ValueMap>,
    grouped: bool,
    exe: &str,
    spec: EnhVerbSpec<'_>,
) {
    let parent_shell = if grouped {
        ensure_group_root(desired, spec.root, exe, spec.applies_to)
    } else {
        format!("{CLASSES}\\{}\\shell", spec.root)
    };
    let verb_key = if grouped {
        format!(
            "{parent_shell}\\05{:02}_CandyKitEnh_{}",
            spec.order, spec.action
        )
    } else {
        format!("{parent_shell}\\CandyKitEnh_{}", spec.action)
    };
    let placeholder = if spec.root == "Directory\\Background" {
        "%V"
    } else {
        "%1"
    };
    let mut values = ValueMap::new();
    text_value(&mut values, None, spec.title);
    text_value(&mut values, Some("Icon"), format!("{exe},-1"));
    text_value(&mut values, Some("MultiSelectModel"), "Single");
    if let Some(aqs) = spec.applies_to {
        text_value(&mut values, Some("AppliesTo"), aqs);
    }
    if spec.uac_shield {
        text_value(&mut values, Some("HasLUAShield"), "");
    }
    desired.insert(verb_key.clone(), values);
    let mut cmd = ValueMap::new();
    text_value(
        &mut cmd,
        None,
        format!("\"{exe}\" ctx enh {} \"{placeholder}|\"", spec.action),
    );
    desired.insert(format!("{verb_key}\\command"), cmd);
}

pub(super) fn append_enhancements(
    desired: &mut BTreeMap<String, ValueMap>,
    grouped: bool,
    exe: &str,
    enh: EnhFlags,
) {
    let file_only = Some("NOT (System.ItemType:=\"Directory\")");
    let dir_only = Some("System.ItemType:=\"Directory\"");
    let dll_ocx = Some("System.FileExtension:=\".dll\" OR System.FileExtension:=\".ocx\"");

    if enh.copy_content {
        let (root, aqs) = if grouped {
            ("AllFilesystemObjects", file_only)
        } else {
            ("*", None)
        };
        insert_enh_verb(
            desired,
            grouped,
            exe,
            EnhVerbSpec {
                root,
                order: 1,
                action: "copy_content",
                title: crate::t(MsgKey::CtxEnhCopyContentTitle),
                applies_to: aqs,
                uac_shield: false,
            },
        );
    }
    if enh.file_hash {
        let (root, aqs) = if grouped {
            ("AllFilesystemObjects", file_only)
        } else {
            ("*", None)
        };
        insert_enh_verb(
            desired,
            grouped,
            exe,
            EnhVerbSpec {
                root,
                order: 2,
                action: "file_hash",
                title: crate::t(MsgKey::CtxEnhFileHashTitle),
                applies_to: aqs,
                uac_shield: false,
            },
        );
    }
    if enh.perm_delete {
        insert_enh_verb(
            desired,
            grouped,
            exe,
            EnhVerbSpec {
                root: "AllFilesystemObjects",
                order: 3,
                action: "perm_delete",
                title: crate::t(MsgKey::CtxEnhPermDeleteTitle),
                applies_to: None,
                uac_shield: false,
            },
        );
    }
    if enh.open_terminal {
        let targets: [(&str, Option<&str>); 3] = if grouped {
            [
                ("AllFilesystemObjects", dir_only),
                ("Directory\\Background", None),
                ("Drive", None),
            ]
        } else {
            [
                ("Directory", None),
                ("Directory\\Background", None),
                ("Drive", None),
            ]
        };
        for (root, aqs) in targets {
            insert_enh_verb(
                desired,
                grouped,
                exe,
                EnhVerbSpec {
                    root,
                    order: 4,
                    action: "open_terminal",
                    title: crate::t(MsgKey::CtxEnhOpenTerminalTitle),
                    applies_to: aqs,
                    uac_shield: false,
                },
            );
        }
    }
    if enh.open_admin_terminal {
        let targets: [(&str, Option<&str>); 3] = if grouped {
            [
                ("AllFilesystemObjects", dir_only),
                ("Directory\\Background", None),
                ("Drive", None),
            ]
        } else {
            [
                ("Directory", None),
                ("Directory\\Background", None),
                ("Drive", None),
            ]
        };
        for (root, aqs) in targets {
            insert_enh_verb(
                desired,
                grouped,
                exe,
                EnhVerbSpec {
                    root,
                    order: 5,
                    action: "open_admin_terminal",
                    title: crate::t(MsgKey::CtxEnhOpenAdminTerminalTitle),
                    applies_to: aqs,
                    uac_shield: true,
                },
            );
        }
    }
    if enh.take_ownership {
        insert_enh_verb(
            desired,
            grouped,
            exe,
            EnhVerbSpec {
                root: "AllFilesystemObjects",
                order: 6,
                action: "take_ownership",
                title: crate::t(MsgKey::CtxEnhTakeOwnershipTitle),
                applies_to: None,
                uac_shield: true,
            },
        );
    }
    if enh.toggle_hidden {
        insert_enh_verb(
            desired,
            grouped,
            exe,
            EnhVerbSpec {
                root: "Directory\\Background",
                order: 7,
                action: "toggle_hidden",
                title: crate::t(MsgKey::CtxEnhToggleHiddenTitle),
                applies_to: None,
                uac_shield: false,
            },
        );
    }
    if enh.reg_dll {
        let root = if grouped { "AllFilesystemObjects" } else { "*" };
        insert_enh_verb(
            desired,
            grouped,
            exe,
            EnhVerbSpec {
                root,
                order: 8,
                action: "reg_dll",
                title: crate::t(MsgKey::CtxEnhRegDllVerb),
                applies_to: dll_ocx,
                uac_shield: true,
            },
        );
        insert_enh_verb(
            desired,
            grouped,
            exe,
            EnhVerbSpec {
                root,
                order: 9,
                action: "unreg_dll",
                title: crate::t(MsgKey::CtxEnhUnregDllVerb),
                applies_to: dll_ocx,
                uac_shield: true,
            },
        );
    }
    if enh.unblock {
        insert_enh_verb(
            desired,
            grouped,
            exe,
            EnhVerbSpec {
                root: "AllFilesystemObjects",
                order: 10,
                action: "unblock_file",
                title: crate::t(MsgKey::CtxEnhUnblockTitle),
                applies_to: None,
                uac_shield: false,
            },
        );
    }
    if enh.copy_tree {
        let targets: [(&str, Option<&str>); 3] = if grouped {
            [
                ("AllFilesystemObjects", dir_only),
                ("Directory\\Background", None),
                ("Drive", None),
            ]
        } else {
            [
                ("Directory", None),
                ("Directory\\Background", None),
                ("Drive", None),
            ]
        };
        for (root, aqs) in targets {
            insert_enh_verb(
                desired,
                grouped,
                exe,
                EnhVerbSpec {
                    root,
                    order: 11,
                    action: "copy_tree",
                    title: crate::t(MsgKey::CtxEnhCopyTreeTitle),
                    applies_to: aqs,
                    uac_shield: false,
                },
            );
        }
    }
}

/// Keep files and folders on their shared root so mixed selections see one
/// menu too. Scope restrictions move to AppliesTo on the individual rules.
pub(super) fn build_grouped_entries(
    enabled: bool,
    copy: bool,
    exe: &str,
    rules: &[core_ctx::CtxRule],
) -> BTreeMap<String, ValueMap> {
    let legacy = build_entries(enabled, copy, true, exe, rules);
    let mut desired = legacy.clone();
    for root in ALL_ROOTS {
        desired.remove(&format!("{CLASSES}\\{root}\\shell\\{COPY_VERB}"));
        desired.remove(&format!("{CLASSES}\\{root}\\shell\\{RULES_VERB}"));
        let container = format!("{CLASSES}\\{root}\\{RULES_MENU_KEY}");
        desired
            .retain(|path, _| path != &container && !path.starts_with(&format!("{container}\\")));
    }
    // Merge item rules in their original order before assigning separators.
    // The background keeps its original rule set and %V command.
    let item_rules: Vec<_> = rules
        .iter()
        .cloned()
        .map(|mut rule| {
            if rule.scope != core_ctx::SCOPE_BACKGROUND {
                rule.scope = core_ctx::SCOPE_FILE.into();
            }
            rule
        })
        .collect();
    let item_entries = build_entries(enabled, false, true, exe, &item_rules);
    for root in COPY_ROOTS {
        let container = format!("{CLASSES}\\{root}\\{GROUP_MENU_KEY}");
        let menu = format!("{container}\\shell");
        let copy_verb = format!("{CLASSES}\\{root}\\shell\\{COPY_VERB}");
        let copy_values = legacy.get(&copy_verb);
        let (source, rule_root) = if root == "AllFilesystemObjects" {
            (&item_entries, "*")
        } else {
            (&legacy, root)
        };
        let rules_prefix = format!("{CLASSES}\\{rule_root}\\{RULES_MENU_KEY}\\shell\\");
        let mut children: BTreeMap<String, ValueMap> = source
            .iter()
            .filter_map(|(path, values)| {
                path.strip_prefix(&rules_prefix)
                    .map(|suffix| (suffix.to_owned(), values.clone()))
            })
            .collect();
        if root == "AllFilesystemObjects" {
            for (suffix, values) in &mut children {
                if suffix.contains('\\') {
                    continue;
                }
                let Some((_, id)) = suffix.split_once('_') else {
                    continue;
                };
                let Some(rule) = rules.iter().find(|rule| rule.id == id) else {
                    continue;
                };
                let scope = match rule.scope.as_str() {
                    core_ctx::SCOPE_FILE => Some("NOT (System.ItemType:=\"Directory\")"),
                    core_ctx::SCOPE_DIR => Some("System.ItemType:=\"Directory\""),
                    _ => None,
                };
                if let Some(scope) = scope {
                    let filter = match values.get(&Some("AppliesTo".into())) {
                        Some(RegistryValue::Text(pattern)) => format!("({scope}) AND ({pattern})"),
                        _ => scope.to_owned(),
                    };
                    text_value(values, Some("AppliesTo"), filter);
                }
            }
        }
        if copy_values.is_none() && children.is_empty() {
            continue;
        }
        let mut values = ValueMap::new();
        text_value(&mut values, None, "CandyKit");
        text_value(&mut values, Some("Icon"), format!("{exe},-1"));
        let model = if copy_values.is_some() {
            "Player"
        } else {
            children
                .iter()
                .filter(|(suffix, _)| !suffix.contains('\\'))
                .filter_map(
                    |(_, child)| match child.get(&Some("MultiSelectModel".into())) {
                        Some(RegistryValue::Text(model)) => Some(model.as_str()),
                        _ => None,
                    },
                )
                .max_by_key(|model| match *model {
                    "Player" => 2,
                    "Document" => 1,
                    _ => 0,
                })
                .unwrap_or("Single")
        };
        text_value(&mut values, Some("MultiSelectModel"), model);
        text_value(
            &mut values,
            Some("ExtendedSubCommandsKey"),
            format!("{root}\\{GROUP_MENU_KEY}"),
        );
        // With copy tools off, suppress an otherwise empty parent menu.
        if copy_values.is_none() {
            let filters: Option<Vec<_>> = children
                .iter()
                .filter(|(suffix, _)| !suffix.contains('\\'))
                .map(|(_, child)| match child.get(&Some("AppliesTo".into())) {
                    Some(RegistryValue::Text(filter)) => Some(format!("({filter})")),
                    _ => None,
                })
                .collect();
            if let Some(filters) = filters.filter(|filters| !filters.is_empty()) {
                text_value(&mut values, Some("AppliesTo"), filters.join(" OR "));
            }
        }
        desired.insert(format!("{CLASSES}\\{root}\\shell\\{GROUP_VERB}"), values);
        desired.insert(container, ValueMap::new());
        desired.insert(menu.clone(), ValueMap::new());
        if let Some(copy_values) = copy_values {
            let mut values = copy_values.clone();
            if !children.is_empty() {
                values.insert(
                    Some("CommandFlags".into()),
                    RegistryValue::Dword(ECF_SEPARATOR_AFTER),
                );
            }
            desired.insert(format!("{menu}\\000_{COPY_VERB}"), values);
        }
        for (suffix, values) in children {
            desired.insert(format!("{menu}\\{suffix}"), values);
        }
    }
    desired
}

pub(super) fn build_entries(
    enabled: bool,
    copy: bool,
    submenu: bool,
    exe: &str,
    rules: &[core_ctx::CtxRule],
) -> BTreeMap<String, ValueMap> {
    let mut desired = BTreeMap::new();
    if !enabled || exe.is_empty() {
        return desired;
    }
    let app_icon = format!("{exe},-1");
    {
        for index in 0..CLASS_COUNT {
            if (index < RULE_CLASS && !copy)
                || (index == RULE_CLASS
                    && !rules.iter().any(|rule| rule.enabled && !rule.separator))
            {
                continue;
            }
            let class = format!("{CLASSES}\\CLSID\\{}", class_name(index));
            let mut values = ValueMap::new();
            text_value(&mut values, None, "CandyKit shell selection");
            desired.insert(class.clone(), values);
            let mut server = ValueMap::new();
            text_value(&mut server, None, format!("\"{exe}\" ctx-selection"));
            text_value(&mut server, Some("ServerExecutable"), exe);
            desired.insert(format!("{class}\\LocalServer32"), server);
        }
    }
    if copy {
        for root in COPY_ROOTS {
            let placeholder = if root == "Directory\\Background" {
                "%V"
            } else {
                "%L"
            };
            let container = format!("{CLASSES}\\{root}\\{COPY_MENU_KEY}");
            let mut values = ValueMap::new();
            text_value(&mut values, None, crate::t(MsgKey::CtxMenuCopyTitle));
            text_value(&mut values, Some("Icon"), &app_icon);
            text_value(&mut values, Some("MultiSelectModel"), "Player");
            text_value(
                &mut values,
                Some("ExtendedSubCommandsKey"),
                format!("{root}\\{COPY_MENU_KEY}"),
            );
            desired.insert(format!("{CLASSES}\\{root}\\shell\\{COPY_VERB}"), values);
            desired.insert(container.clone(), ValueMap::new());
            desired.insert(format!("{container}\\shell"), ValueMap::new());
            for (index, (format, reg_key, label_key)) in COPY_SUB_FORMATS.iter().enumerate() {
                if *format == core_ctx::COPY_FORMAT_TARGET && root != "AllFilesystemObjects" {
                    continue;
                }
                let child = format!("{container}\\shell\\{index:03}_{reg_key}");
                let mut values = ValueMap::new();
                text_value(&mut values, None, crate::t(*label_key));
                text_value(&mut values, Some("Icon"), &app_icon);
                text_value(&mut values, Some("MultiSelectModel"), "Player");
                if *format == core_ctx::COPY_FORMAT_TARGET {
                    text_value(
                        &mut values,
                        Some("AppliesTo"),
                        core_ctx::applies_to_aqs(&[".lnk".into()]).unwrap(),
                    );
                }
                if COPY_GROUP_SEPS.contains(&index) {
                    values.insert(
                        Some("CommandFlags".into()),
                        RegistryValue::Dword(ECF_SEPARATOR_AFTER),
                    );
                }
                desired.insert(child.clone(), values);
                let mut command = ValueMap::new();
                text_value(
                    &mut command,
                    None,
                    // The invalid-path sentinel prevents a drive root's
                    // trailing slash from escaping the argument's quote.
                    format!("\"{exe}\" ctx copy {format} \"{placeholder}|\""),
                );
                // Background verbs retain %V; file/drive verbs receive the
                // complete IShellItemArray in one out-of-process COM call.
                if root != "Directory\\Background" {
                    let class_index = FORMATS
                        .iter()
                        .position(|candidate| candidate == format)
                        .expect("known copy format");
                    text_value(
                        &mut command,
                        Some("DelegateExecute"),
                        class_name(class_index),
                    );
                }
                desired.insert(format!("{child}\\command"), command);
            }
        }
    }
    let rules: Vec<_> = rules
        .iter()
        .take(core_ctx::MAX_CTX_RULES)
        .filter(|r| r.enabled)
        .collect();
    let submenu = submenu || rules.iter().any(|r| r.separator);
    for root in ["*", "Directory", "Directory\\Background"] {
        let applicable: Vec<_> = rules
            .iter()
            .enumerate()
            .filter(|(_, r)| r.separator || core_ctx::scope_roots(&r.scope).contains(&root))
            .collect();
        if !applicable.iter().any(|(_, r)| !r.separator) {
            continue;
        }
        let menu = if submenu {
            let container = format!("{CLASSES}\\{root}\\{RULES_MENU_KEY}");
            let mut values = ValueMap::new();
            text_value(&mut values, None, crate::t(MsgKey::CtxRulesMenuTitle));
            text_value(&mut values, Some("Icon"), &app_icon);
            let model = applicable
                .iter()
                .filter(|(_, rule)| !rule.separator)
                .map(|(_, rule)| match rule.selection_mode {
                    core_ctx::SelectionMode::Single => (0, "Single"),
                    core_ctx::SelectionMode::Each => (1, "Document"),
                    core_ctx::SelectionMode::Together => (2, "Player"),
                })
                .max()
                .map_or("Single", |(_, model)| model);
            text_value(&mut values, Some("MultiSelectModel"), model);
            text_value(
                &mut values,
                Some("ExtendedSubCommandsKey"),
                format!("{root}\\{RULES_MENU_KEY}"),
            );
            desired.insert(format!("{CLASSES}\\{root}\\shell\\{RULES_VERB}"), values);
            desired.insert(container.clone(), ValueMap::new());
            desired.insert(format!("{container}\\shell"), ValueMap::new());
            format!("{container}\\shell")
        } else {
            format!("{CLASSES}\\{root}\\shell")
        };
        let mut previous: Option<String> = None;
        let mut separator = false;
        for (index, rule) in applicable {
            if rule.separator {
                separator = true;
                continue;
            }
            if submenu
                && separator
                && let Some(previous) = &previous
            {
                desired.get_mut(previous).unwrap().insert(
                    Some("CommandFlags".into()),
                    RegistryValue::Dword(ECF_SEPARATOR_AFTER),
                );
            }
            separator = false;
            let child = format!("{menu}\\CandyKitRule{index:03}_{}", rule.id);
            let mut values = ValueMap::new();
            text_value(&mut values, None, &rule.title);
            text_value(&mut values, Some("Icon"), rule_icon(rule, &app_icon));
            text_value(
                &mut values,
                Some("MultiSelectModel"),
                match rule.selection_mode {
                    core_ctx::SelectionMode::Single => "Single",
                    core_ctx::SelectionMode::Each => "Document",
                    core_ctx::SelectionMode::Together => "Player",
                },
            );
            if let Some(aqs) = core_ctx::applies_to_aqs(&rule.patterns) {
                text_value(&mut values, Some("AppliesTo"), aqs);
            }
            desired.insert(child.clone(), values);
            let placeholder = if root == "Directory\\Background" {
                "%V"
            } else {
                "%L"
            };
            let mut command = ValueMap::new();
            text_value(
                &mut command,
                None,
                format!("\"{exe}\" ctx rule {} \"{placeholder}|\"", rule.id),
            );
            if root != "Directory\\Background" {
                text_value(
                    &mut command,
                    Some("DelegateExecute"),
                    class_name(RULE_CLASS),
                );
            }
            desired.insert(format!("{child}\\command"), command);
            previous = Some(child);
        }
    }
    desired
}

pub(super) fn collect_tree(path: String, keys: &mut Vec<String>) {
    for child in subkeys(&path) {
        collect_tree(format!("{path}\\{child}"), keys);
    }
    keys.push(path);
}

/// Enumerate only our verbs, cascade containers and fixed COM classes
/// (including pre-v3.0 `IdleTrigger*` keys so sync removes them cleanly).
pub(super) fn owned_keys() -> Vec<String> {
    let mut owned = Vec::new();
    for index in 0..CLASS_COUNT {
        let path = format!("{CLASSES}\\CLSID\\{}", class_name(index));
        if key_exists(&path) {
            collect_tree(path, &mut owned);
        }
    }
    let prefix = core_ctx::VERB_PREFIX.to_ascii_lowercase();
    for root in ALL_ROOTS {
        let shell = format!("{CLASSES}\\{root}\\shell");
        for name in subkeys(&shell) {
            let lower = name.to_ascii_lowercase();
            // Include retired `IdleTrigger` verbs for delete-only cleanup so
            // upgraded machines never keep dead Explorer menu entries.
            if lower.starts_with(&prefix) || lower.starts_with("idletrigger") {
                collect_tree(format!("{shell}\\{name}"), &mut owned);
            }
        }
        for name in [
            COPY_MENU_KEY,
            RULES_MENU_KEY,
            GROUP_MENU_KEY,
            "IdleTriggerCopyMenu",
            "IdleTriggerRulesMenu",
            "IdleTriggerMenu",
        ] {
            let path = format!("{CLASSES}\\{root}\\{name}");
            if key_exists(&path) {
                collect_tree(path, &mut owned);
            }
        }
    }
    owned
}

pub(super) fn current_values(path: &str) -> ValueMap {
    let mut values = ValueMap::new();
    for name in [
        None,
        Some("Icon"),
        Some("AppliesTo"),
        Some("ExtendedSubCommandsKey"),
        Some("MUIVerb"),
        Some("MultiSelectModel"),
        Some("DelegateExecute"),
        Some("ServerExecutable"),
        Some("HasLUAShield"),
    ] {
        if let Some(value) = read_sz(path, name) {
            text_value(&mut values, name, value);
        }
    }
    if let Some(value) = read_dword(path, "CommandFlags") {
        values.insert(Some("CommandFlags".into()), RegistryValue::Dword(value));
    }
    values
}

static SYNC_LOCK: std::sync::Mutex<()> = std::sync::Mutex::new(());

pub(super) fn contains_registry_path(desired: &BTreeMap<String, ValueMap>, path: &str) -> bool {
    desired.keys().any(|key| key.eq_ignore_ascii_case(path))
}

pub fn sync(reason: &str) -> (bool, usize) {
    let _writer = crate::runtime::config_writer();
    let _sync = crate::runtime::lock(&SYNC_LOCK);
    // Delete-only cleanup of retired `IdleTrigger` class marker (no migration).
    let _ = delete_tree("Software\\Classes\\IdleTrigger");
    let desired = match desired_entries() {
        Ok(desired) => desired,
        Err(err) => {
            crate::log_line(&format!("ctx sync ({reason}) blocked: {err}"));
            return registration_status_locked();
        }
    };
    let mut failed = false;
    let mut changed = false;
    // Publish children/commands before removing stale keys. A failed write
    // must not remove the previous working menu.
    let is_class = |path: &String| path.starts_with(&format!("{CLASSES}\\CLSID\\"));
    // Make COM activation available before publishing DelegateExecute verbs.
    let entries = desired
        .iter()
        .rev()
        .filter(|(path, _)| is_class(path))
        .chain(desired.iter().rev().filter(|(path, _)| !is_class(path)));
    for (path, values) in entries {
        if failed && !is_class(path) {
            break;
        }
        let current = current_values(path);
        for (name, value) in values {
            if current.get(name) == Some(value) {
                continue;
            }
            let written = match value {
                RegistryValue::Text(value) => write_sz(path, name.as_deref(), value),
                RegistryValue::Dword(value) => write_dword(path, name.as_deref(), *value),
            };
            failed |= !written;
            changed |= written;
        }
        for name in current.keys().filter(|name| !values.contains_key(*name)) {
            let removed = delete_value(path, name.as_deref().unwrap_or(""));
            failed |= !removed;
            changed |= removed;
        }
    }
    if !failed {
        for path in owned_keys() {
            if !contains_registry_path(&desired, &path) {
                let removed = delete_tree(&path);
                failed |= !removed;
                changed |= removed;
            }
        }
    }
    if changed {
        unsafe {
            windows::Win32::UI::Shell::SHChangeNotify(
                windows::Win32::UI::Shell::SHCNE_ASSOCCHANGED,
                windows::Win32::UI::Shell::SHCNF_IDLIST,
                None,
                None,
            );
        }
    }
    crate::log_line(&format!("ctx sync ({reason}): failed={failed}"));
    registration_status_locked()
}

pub fn registration_healthy() -> bool {
    let _writer = crate::runtime::config_writer();
    let _sync = crate::runtime::lock(&SYNC_LOCK);
    let Ok(desired) = desired_entries() else {
        return false;
    };
    desired
        .iter()
        .all(|(path, values)| key_exists(path) && current_values(path) == *values)
        && owned_keys()
            .iter()
            .all(|path| contains_registry_path(&desired, path))
}

pub fn registration_blocked() -> bool {
    let _writer = crate::runtime::config_writer();
    desired_entries().is_err()
}

/// Count commands, including cascades; a container is never a rule.
/// Caller must hold `SYNC_LOCK`.
pub(super) fn registration_status_locked() -> (bool, usize) {
    let mut copy = false;
    let mut ids = std::collections::BTreeSet::new();
    for path in owned_keys() {
        if !path.ends_with("\\command") {
            continue;
        }
        let Some(command) = read_sz(&path, None) else {
            continue;
        };
        if command.contains(" ctx copy ") {
            copy = true;
        }
        if let Some((_, tail)) = command.split_once(" ctx rule ")
            && let Some(id) = tail.split_whitespace().next()
        {
            ids.insert(id.to_ascii_lowercase());
        }
    }
    (copy, ids.len())
}
