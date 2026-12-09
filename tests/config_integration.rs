use std::collections::HashMap;
use std::fs;
use std::path::Path;

use sshm::config::{
    add_ssh_host_to_file, delete_ssh_host_from_file, delete_ssh_host_from_file_with_line,
    filter_visible_hosts, format_ssh_options_for_command, get_all_config_files_from_base,
    get_config_files_excluding_current, host_exists_in_specific_file,
    is_part_of_multi_host_declaration, move_host_to_file_from_base, parse_ssh_config_file,
    parse_ssh_options_from_command, quick_host_exists_in_file, update_multi_host_block,
    update_ssh_host_in_file, SSHHost,
};
use tempfile::TempDir;

const MATCH_BLOCK: &str =
    "Match Host raspi exec \"true\"\n    HostName 192.168.1.100\n    User pi\n";

fn write_file(path: &Path, content: &str) {
    if let Some(parent) = path.parent() {
        fs::create_dir_all(parent).unwrap();
    }
    fs::write(path, content).unwrap();
}

fn hosts_by_name(path: &Path) -> HashMap<String, Vec<SSHHost>> {
    let hosts = parse_ssh_config_file(path).unwrap();
    let mut map: HashMap<String, Vec<SSHHost>> = HashMap::new();
    for h in hosts {
        map.entry(h.name.clone()).or_default().push(h);
    }
    map
}

fn parse_single_host(body: &str) -> SSHHost {
    let dir = TempDir::new().unwrap();
    let cfg = dir.path().join("config");
    write_file(&cfg, &format!("Host h\n{body}\n"));
    let hosts = parse_ssh_config_file(&cfg).unwrap();
    hosts
        .into_iter()
        .find(|h| h.name == "h")
        .expect("host h not found")
}

#[test]
fn test_parse_follows_openssh_syntax() {
    type SyntaxCase = (&'static str, &'static str, fn(&SSHHost) -> &str, &'static str);
    let cases: &[SyntaxCase] = &[
        (
            "double quotes keep inner spaces",
            r#"    IdentityFile "/a  b/id""#,
            |h| &h.identity,
            r#"/a  b/id"#,
        ),
        (
            "single quotes",
            r#"    IdentityFile '/a b/id'"#,
            |h| &h.identity,
            r#"/a b/id"#,
        ),
        (
            "escaped space",
            r#"    IdentityFile /a\ b/id"#,
            |h| &h.identity,
            r#"/a b/id"#,
        ),
        (
            "windows path unquoted",
            r#"    IdentityFile C:\Users\me\id"#,
            |h| &h.identity,
            r#"C:\Users\me\id"#,
        ),
        (
            "windows path double-quoted",
            r#"    IdentityFile "C:\Users\me\id""#,
            |h| &h.identity,
            r#"C:\Users\me\id"#,
        ),
        (
            "escaped backslashes",
            r#"    IdentityFile C:\\x\\id"#,
            |h| &h.identity,
            r#"C:\x\id"#,
        ),
        (
            "escaped quote inside double quotes",
            r#"    IdentityFile "/a\"b""#,
            |h| &h.identity,
            r#"/a"b"#,
        ),
        (
            "backslash kept inside single quotes",
            r#"    IdentityFile '/a\ b'"#,
            |h| &h.identity,
            r#"/a\ b"#,
        ),
        (
            "backslash-space kept inside double quotes",
            r#"    IdentityFile "/a\ b""#,
            |h| &h.identity,
            r#"/a\ b"#,
        ),
        (
            "quoted part glued to text",
            r#"    IdentityFile "/a"b"#,
            |h| &h.identity,
            r#"/ab"#,
        ),
        (
            "trailing comment",
            r#"    IdentityFile /a/id # old key"#,
            |h| &h.identity,
            r#"/a/id"#,
        ),
        (
            "hash inside a word",
            r#"    IdentityFile /a/id#x"#,
            |h| &h.identity,
            r#"/a/id#x"#,
        ),
        (
            "hash inside quotes",
            r#"    IdentityFile "/a #b""#,
            |h| &h.identity,
            r#"/a #b"#,
        ),
        (
            "key=value",
            r#"    IdentityFile=/a/id"#,
            |h| &h.identity,
            r#"/a/id"#,
        ),
        (
            "key = value",
            r#"    IdentityFile = /a/id"#,
            |h| &h.identity,
            r#"/a/id"#,
        ),
        (
            "tab separators",
            "\tIdentityFile\t/a/id",
            |h| &h.identity,
            r#"/a/id"#,
        ),
        (
            "quoted user",
            r#"    User "john doe""#,
            |h| &h.user,
            "john doe",
        ),
        (
            "quoted hostname",
            r#"    HostName "ex.com""#,
            |h| &h.hostname,
            "ex.com",
        ),
        (
            "proxycommand kept raw",
            r#"    ProxyCommand ssh -W "%h:%p" bastion # c"#,
            |h| &h.proxy_command,
            r#"ssh -W "%h:%p" bastion # c"#,
        ),
    ];

    for (name, line, getter, want) in cases {
        let host = parse_single_host(line);
        assert_eq!(getter(&host), *want, "case '{name}'");
    }
}

#[test]
fn test_parse_lenient_where_openssh_rejects() {
    assert_eq!(
        parse_single_host(r#"    IdentityFile C:\My Drive\key"#).identity,
        r#"C:\My Drive\key"#
    );
    assert_eq!(
        parse_single_host(r#"    IdentityFile "/a b"#).identity,
        "/a b"
    );
}

#[test]
fn test_include_quoted_paths_multiple_patterns_and_quick_search() {
    let dir = TempDir::new().unwrap();
    let spaced = dir.path().join("conf d");
    fs::create_dir_all(&spaced).unwrap();

    write_file(
        &spaced.join("a.conf"),
        "Host spaced-host\n    HostName a.example.com\n",
    );
    write_file(
        &dir.path().join("b.conf"),
        "Host second-host\n    HostName b.example.com\n",
    );
    write_file(
        &dir.path().join("c.conf"),
        "Host third-host\n    HostName c.example.com\n",
    );
    // Should be skipped as non-SSH files
    write_file(&spaced.join("README.md"), "# Documentation\nHost not-a-host\n");
    write_file(&spaced.join("a.conf.backup"), "Host backup-host\n");

    let spaced_glob = format!("{}/{}", spaced.display(), "*");
    let main_cfg = dir.path().join("config");
    write_file(
        &main_cfg,
        &format!(
            "Include \"{spaced_glob}\" # spaced dir\n\
             Include b.conf c.conf\n\
             Host=equals-host\n    HostName eq.example.com\n\
             Host 'quoted host' other # comment\n    HostName q.example.com\n"
        ),
    );

    let hosts = parse_ssh_config_file(&main_cfg).unwrap();
    let names: Vec<&str> = hosts.iter().map(|h| h.name.as_str()).collect();
    for expected in [
        "spaced-host",
        "second-host",
        "third-host",
        "equals-host",
        "quoted host",
        "other",
    ] {
        assert!(names.contains(&expected), "missing {expected} in {names:?}");
        assert!(quick_host_exists_in_file(expected, &main_cfg).unwrap());
    }
    assert!(!names.contains(&"not-a-host"));
    assert!(!names.contains(&"backup-host"));
    assert!(!quick_host_exists_in_file("comment", &main_cfg).unwrap());
}

#[test]
fn test_circular_include_does_not_loop() {
    let dir = TempDir::new().unwrap();
    let a = dir.path().join("a.conf");
    let b = dir.path().join("b.conf");
    write_file(&a, "Include b.conf\nHost host-a\n    HostName 10.0.0.1\n");
    write_file(&b, "Include a.conf\nHost host-b\n    HostName 10.0.0.2\n");

    let hosts = parse_ssh_config_file(&a).unwrap();
    assert_eq!(hosts.len(), 2);
}

#[test]
fn test_proxy_command_roundtrip() {
    for cmd in ["ssh -W %h:%p bastion", "none"] {
        let dir = TempDir::new().unwrap();
        let cfg = dir.path().join("config");
        let host = SSHHost {
            name: "proxied".into(),
            hostname: "example.com".into(),
            proxy_command: cmd.into(),
            ..Default::default()
        };
        add_ssh_host_to_file(&host, &cfg).unwrap();
        let hosts = parse_ssh_config_file(&cfg).unwrap();
        assert_eq!(hosts.len(), 1);
        assert_eq!(hosts[0].proxy_command, cmd);
        assert_eq!(hosts[0].options, "");
    }
}

#[test]
fn test_options_roundtrip_and_typed_formats() {
    let roundtrip_cases = [
        "SetEnv TERM=xterm-256color",
        "SendEnv LANG LC_*",
        "CertificateFile ~/.ssh/id-other-cert.pub",
        r#"LocalCommand echo "a b""#,
        "ServerAliveInterval 60",
        "SetEnv TERM=xterm-256color\nSendEnv LANG LC_*\nServerAliveInterval 60",
    ];
    for opts in roundtrip_cases {
        let shown = format_ssh_options_for_command(opts);
        let back = parse_ssh_options_from_command(&shown);
        assert_eq!(back, opts, "shown={shown:?}");
    }

    let typed_cases = [
        (
            "-o Compression=yes -o ServerAliveInterval=60",
            "Compression yes\nServerAliveInterval 60",
        ),
        ("Compression yes", "Compression yes"),
        ("ForwardX11 true", "ForwardX11 true"),
        (
            "-o SetEnv=TERM=xterm-256color",
            "SetEnv TERM=xterm-256color",
        ),
        ("-oServerAliveInterval=30", "ServerAliveInterval 30"),
        (
            "-o CertificateFile=~/.ssh/id-other",
            "CertificateFile ~/.ssh/id-other",
        ),
        ("LocalCommand tool -opt", "LocalCommand tool -opt"),
        (
            "Compression yes -o ForwardX11=yes",
            "Compression yes\nForwardX11 yes",
        ),
        (
            "Compression=yes -o ForwardX11=yes",
            "Compression yes\nForwardX11 yes",
        ),
        ("-o LocalCommand=tool -opt", "LocalCommand tool -opt"),
    ];
    for (typed, want) in typed_cases {
        assert_eq!(parse_ssh_options_from_command(typed), want, "typed={typed:?}");
    }
}

#[test]
fn test_write_symmetry_tricky_values() {
    let tricky_values = [
        r#"/a b/id"#,
        r#"/a  b/id"#,
        "/a\tb/id",
        r#"/a"b/id"#,
        r#"/a'b/id"#,
        r#"/a\b/id"#,
        r#"/a\\b\"c\'d\ e"#,
        r#"C:\my dir\"#,
        r#"#a/id"#,
        r#"=a/id"#,
        r#"C:\Users\me\id"#,
        r#"C:\My Drive\key"#,
    ];

    for val in tricky_values {
        let dir = TempDir::new().unwrap();
        let cfg = dir.path().join("config");
        let host = SSHHost {
            name: "h".into(),
            hostname: val.into(),
            user: val.into(),
            identity: "/main".into(),
            extra_identities: vec![val.into()],
            ..Default::default()
        };
        add_ssh_host_to_file(&host, &cfg).unwrap();
        let read_back = &hosts_by_name(&cfg)["h"][0];
        assert_eq!(read_back.hostname, val);
        assert_eq!(read_back.user, val);
        assert_eq!(read_back.extra_identities, vec![val.to_string()]);
    }
}

#[test]
fn test_quoted_host_name_crud_roundtrip() {
    let dir = TempDir::new().unwrap();
    let cfg = dir.path().join("config");
    add_ssh_host_to_file(
        &SSHHost {
            name: "my host".into(),
            hostname: "a.example.com".into(),
            ..Default::default()
        },
        &cfg,
    )
    .unwrap();

    assert!(host_exists_in_specific_file("my host", &cfg).unwrap());
    let mut host = hosts_by_name(&cfg)["my host"][0].clone();
    host.hostname = "b.example.com".into();
    update_ssh_host_in_file("my host", &host, &cfg).unwrap();
    assert_eq!(hosts_by_name(&cfg)["my host"][0].hostname, "b.example.com");

    delete_ssh_host_from_file_with_line("my host", &cfg, host.line_number).unwrap();
    assert!(!host_exists_in_specific_file("my host", &cfg).unwrap());
}

#[test]
fn test_match_blocks_preserved_across_parse_edit_delete_move() {
    // Parse ends Host block on Match
    for match_line in [
        r#"Match Host raspi exec "true""#,
        "  match host raspi",
        "MATCH=host raspi",
    ] {
        let dir = TempDir::new().unwrap();
        let cfg = dir.path().join("config");
        write_file(
            &cfg,
            &format!(
                "Host raspi\n    HostName 192.168.1.200\n{match_line}\n    HostName 192.168.1.100\n    User pi\n    Compression yes\n"
            ),
        );
        let raspi = &hosts_by_name(&cfg)["raspi"][0];
        assert_eq!(raspi.hostname, "192.168.1.200");
        assert!(raspi.user.is_empty());
        assert!(raspi.options.is_empty());
    }

    // Save keeps Match block with or without blank line
    for sep in ["\n", ""] {
        let dir = TempDir::new().unwrap();
        let cfg = dir.path().join("config");
        let content = format!(
            "Host raspi\n    HostName 192.168.1.200\n{sep}{MATCH_BLOCK}\nHost other\n    HostName other.example.com\n"
        );
        write_file(&cfg, &content);
        let raspi = hosts_by_name(&cfg)["raspi"][0].clone();
        update_ssh_host_in_file("raspi", &raspi, &cfg).unwrap();
        let saved = fs::read_to_string(&cfg).unwrap();
        assert_eq!(saved.matches(MATCH_BLOCK).count(), 1);
    }

    // Delete keeps Match block
    {
        let dir = TempDir::new().unwrap();
        let cfg = dir.path().join("config");
        write_file(
            &cfg,
            &format!(
                "Host raspi\n    HostName 192.168.1.200\n{MATCH_BLOCK}\nHost other\n    HostName other.example.com\n"
            ),
        );
        delete_ssh_host_from_file("raspi", &cfg).unwrap();
        let saved = fs::read_to_string(&cfg).unwrap();
        assert_eq!(saved.matches(MATCH_BLOCK).count(), 1);
        let map = hosts_by_name(&cfg);
        assert!(!map.contains_key("raspi"));
        assert_eq!(map["other"].len(), 1);
    }

    // Move leaves Match block in source and copies nothing of it to target
    {
        let dir = TempDir::new().unwrap();
        let source = dir.path().join("config");
        let target = dir.path().join("other.conf");
        write_file(
            &source,
            &format!(
                "Include other.conf\n\nHost raspi\n    HostName 192.168.1.200\n{MATCH_BLOCK}\nHost other\n    HostName other.example.com\n"
            ),
        );
        write_file(&target, "");

        let excl = get_config_files_excluding_current("raspi", Some(&source)).unwrap();
        assert_eq!(excl.len(), 1);

        move_host_to_file_from_base("raspi", &target, Some(&source)).unwrap();
        let src_after = fs::read_to_string(&source).unwrap();
        assert_eq!(src_after.matches(MATCH_BLOCK).count(), 1);
        let tgt_after = fs::read_to_string(&target).unwrap();
        assert!(!tgt_after.to_ascii_lowercase().contains("match"));
        assert_eq!(hosts_by_name(&target)["raspi"][0].hostname, "192.168.1.200");
    }
}

#[test]
fn test_negated_patterns_preserved() {
    let dir = TempDir::new().unwrap();
    let cfg = dir.path().join("config");
    write_file(
        &cfg,
        "Host some-hosts* !except-this-host\n    User u\n\nHost web !web-old\n    HostName web.example.com\n",
    );

    let map = hosts_by_name(&cfg);
    assert_eq!(map.len(), 1);
    assert_eq!(map["web"].len(), 1);
    assert!(!quick_host_exists_in_file("!except-this-host", &cfg).unwrap());
    assert!(!quick_host_exists_in_file("!web-old", &cfg).unwrap());

    let mut web = map["web"][0].clone();
    web.hostname = "new.example.com".into();
    update_ssh_host_in_file("web", &web, &cfg).unwrap();
    let content = fs::read_to_string(&cfg).unwrap();
    assert!(content.contains("Host web !web-old"));

    // Multi-host with negation
    let cfg2 = dir.path().join("config2");
    write_file(&cfg2, "Host a b !c\n    HostName shared.example.com\n");
    let (is_multi, names) = is_part_of_multi_host_declaration("a", &cfg2).unwrap();
    assert!(is_multi);
    assert_eq!(names, vec!["a", "b"]);
    let host_a = hosts_by_name(&cfg2)["a"][0].clone();
    update_multi_host_block(&names, &names, &host_a, &cfg2).unwrap();
    assert!(fs::read_to_string(&cfg2).unwrap().contains("Host a b !c"));
}

#[test]
fn test_extra_identities_and_duplicate_line_deletion() {
    let dir = TempDir::new().unwrap();
    let cfg = dir.path().join("config");
    write_file(
        &cfg,
        "Host keys\n    HostName keys.example.com\n    IdentityFile ~/.ssh/a\n    IdentityFile \"~/.ssh/b c\"\n    ForwardAgent yes\n",
    );
    let host = hosts_by_name(&cfg)["keys"][0].clone();
    assert_eq!(host.identity, "~/.ssh/a");
    assert_eq!(host.extra_identities, vec!["~/.ssh/b c"]);

    update_ssh_host_in_file("keys", &host, &cfg).unwrap();
    let saved = fs::read_to_string(&cfg).unwrap();
    assert!(saved.contains("IdentityFile ~/.ssh/a"));
    assert!(saved.contains(r#"IdentityFile "~/.ssh/b c""#));
    assert!(saved.contains("ForwardAgent yes"));

    // Duplicate hosts in one file: delete only the second by line number
    let dup_cfg = dir.path().join("dup");
    write_file(
        &dup_cfg,
        "host dup\n    HostName first.example.com\n\nHost\tdup\n    HostName second.example.com\n",
    );
    let second = hosts_by_name(&dup_cfg)["dup"][1].clone();
    delete_ssh_host_from_file_with_line("dup", &dup_cfg, second.line_number).unwrap();
    let remaining = &hosts_by_name(&dup_cfg)["dup"];
    assert_eq!(remaining.len(), 1);
    assert_eq!(remaining[0].hostname, "first.example.com");
}

#[test]
fn test_filter_visible_hosts_and_all_config_files() {
    let dir = TempDir::new().unwrap();
    let sub = dir.path().join("extra.conf");
    let main = dir.path().join("config");
    write_file(
        &sub,
        "# Tags: hidden, secret\nHost secret-box\n    HostName 10.0.0.99\n",
    );
    write_file(
        &main,
        "Include extra.conf\n\n# Tags: prod\nHost visible-box\n    HostName 10.0.0.1\n",
    );

    let files = get_all_config_files_from_base(Some(&main)).unwrap();
    assert_eq!(files.len(), 2);

    let all = parse_ssh_config_file(&main).unwrap();
    assert_eq!(all.len(), 2);
    let visible = filter_visible_hosts(&all);
    assert_eq!(visible.len(), 1);
    assert_eq!(visible[0].name, "visible-box");
}
