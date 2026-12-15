//! 核心库集成测试：多源压缩、ZIP 密码、压缩级别、解压预览
//! cargo test --test smoke

use std::fs;
use std::path::PathBuf;
use std::sync::atomic::AtomicBool;

fn tmp_dir(tag: &str) -> PathBuf {
    let d = std::env::temp_dir().join(format!("zip3f-test-{}-{}", tag, std::process::id()));
    let _ = fs::remove_dir_all(&d);
    fs::create_dir_all(&d).unwrap();
    d
}

fn make_tree(root: &PathBuf) {
    // root/a.txt (10B) + root/sub/b.txt (20B)
    fs::create_dir_all(root.join("sub")).unwrap();
    fs::write(root.join("a.txt"), b"aaaaaaaaaa").unwrap();
    fs::write(root.join("sub").join("b.txt"), b"bbbbbbbbbbbbbbbbbbbb").unwrap();
}

#[test]
fn multi_source_zip_roundtrip() {
    let d = tmp_dir("multi");
    let src1 = d.join("src1");
    let src2 = d.join("src2");
    make_tree(&src1);
    make_tree(&src2);
    let out = d.join("multi.zip");
    let cancel = AtomicBool::new(false);
    let r = zip3f::compress::run_multi(
        &[src1.clone(), src2.clone()],
        Some(&out),
        None,
        zip3f::Level::Balanced,
        None,
        None,
        &cancel,
        &mut |_| {},
    )
    .unwrap();
    assert_eq!(r.files, 4, "两个目录共 4 个文件");
    assert!(out.exists());

    // 解压并校验
    let dest = d.join("out");
    zip3f::extract::run(&out, Some(&dest)).unwrap();
    assert_eq!(fs::read(dest.join("src1").join("a.txt")).unwrap(), b"aaaaaaaaaa");
    assert_eq!(
        fs::read(dest.join("src2").join("sub").join("b.txt")).unwrap(),
        b"bbbbbbbbbbbbbbbbbbbb"
    );
}

#[test]
fn zip_password_and_preview() {
    let d = tmp_dir("pw");
    let src = d.join("doc.txt");
    fs::write(&src, b"secret content here").unwrap();
    let out = d.join("secret.zip");
    let cancel = AtomicBool::new(false);
    zip3f::compress::run_multi(
        &[src],
        Some(&out),
        Some("zip"),
        zip3f::Level::Balanced,
        Some("123456"),
        None,
        &cancel,
        &mut |_| {},
    )
    .unwrap();

    // 预览应显示加密
    let info = zip3f::extract::preview(&out).unwrap();
    assert_eq!(info.encrypted, Some(true));
    assert_eq!(info.files, 1);
    assert_eq!(info.tree.len(), 1);
    assert_eq!(info.tree[0].name, "doc.txt");

    // 带密码解压
    let dest = d.join("out");
    let cancel = AtomicBool::new(false);
    zip3f::extract::run_with_progress_pw(&out, Some(&dest), Some("123456"), &cancel, &mut |_| {})
        .unwrap();
    assert_eq!(fs::read(dest.join("doc.txt")).unwrap(), b"secret content here");

    // 错误密码应失败，且错误可识别为「密码错误」（GUI 据此提示重输）
    let dest2 = d.join("out2");
    let r = zip3f::extract::run_with_progress_pw(&out, Some(&dest2), Some("wrong"), &cancel, &mut |_| {});
    assert!(r.is_err(), "错误密码解压应失败");
    let err = r.unwrap_err();
    assert!(zip3f::extract::is_wrong_password(&err), "应识别为密码错误: {err}");
    assert!(err.to_string().contains("密码错误"), "提示应含「密码错误」: {err}");
}

#[test]
fn levels_roundtrip() {
    let d = tmp_dir("lvl");
    let src = d.join("src");
    make_tree(&src);
    for (tag, level) in [
        ("fast", zip3f::Level::Fast),
        ("bal", zip3f::Level::Balanced),
        ("small", zip3f::Level::Small),
    ] {
        let out = d.join(format!("{tag}.tar.gz"));
        let cancel = AtomicBool::new(false);
        zip3f::compress::run_multi(
            &[src.clone()],
            Some(&out),
            Some("tar.gz"),
            level,
            None,
            None,
            &cancel,
            &mut |_| {},
        )
        .unwrap();
        let dest = d.join(format!("out-{tag}"));
        zip3f::extract::run(&out, Some(&dest)).unwrap();
        assert_eq!(fs::read(dest.join("src").join("a.txt")).unwrap(), b"aaaaaaaaaa");
    }
}

#[test]
fn preview_tar_tree() {
    let d = tmp_dir("ptree");
    let src = d.join("src");
    make_tree(&src);
    let out = d.join("tree.tar");
    let cancel = AtomicBool::new(false);
    zip3f::compress::run_multi(
        &[src],
        Some(&out),
        Some("tar"),
        zip3f::Level::Balanced,
        None,
        None,
        &cancel,
        &mut |_| {},
    )
    .unwrap();
    let info = zip3f::extract::preview(&out).unwrap();
    assert_eq!(info.files, 2);
    // 顶层应包含 src 目录
    fn dump(nodes: &[zip3f::PreviewNode], indent: &str) {
        for n in nodes {
            eprintln!("{indent}{} dir={} size={} files={}", n.name, n.is_dir, n.size, n.files);
            dump(&n.children, &format!("{indent}  "));
        }
    }
    dump(&info.tree, "");
    let root = info
        .tree
        .iter()
        .find(|n| n.is_dir && n.name == "src")
        .expect("应有 src 目录节点");
    assert_eq!(root.files, 2);
    assert_eq!(root.size, 30);
}

#[test]
fn reject_multi_for_single_file_fmt() {
    let d = tmp_dir("single");
    let a = d.join("a.txt");
    let b = d.join("b.txt");
    fs::write(&a, "a").unwrap();
    fs::write(&b, "b").unwrap();
    let out = d.join("x.gz");
    let cancel = AtomicBool::new(false);
    let r = zip3f::compress::run_multi(
        &[a, b],
        Some(&out),
        Some("gz"),
        zip3f::Level::Balanced,
        None,
        None,
        &cancel,
        &mut |_| {},
    );
    assert!(r.is_err(), "单文件格式多源应报错");
}

#[test]
fn rar_extract_with_sevenzip_engine() {
    // RAR 解压走 7-Zip 引擎：仅在找到 7z.exe 且样本存在时执行
    let sample = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("tests").join("data").join("sample.rar");
    if !sample.exists() {
        eprintln!("skip: 缺少 RAR 测试样本 tests/data/sample.rar");
        return;
    }
    let seven = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("tools").join("7z.exe");
    if !seven.exists() {
        eprintln!("skip: 缺少 tools/7z.exe（RAR 引擎）");
        return;
    }

    let d = tmp_dir("rar");
    let info = zip3f::extract::preview(&sample).unwrap();
    assert_eq!(info.format, zip3f::format::Format::Rar, "应按 magic bytes 识别为 rar");
    assert_eq!(info.files, 1, "样本含 1 个文件");
    assert_eq!(info.bytes, 361666, "样本解压总字节");
    assert_eq!(info.encrypted, Some(false), "样本未加密");

    let dest = d.join("out");
    let cancel = AtomicBool::new(false);
    let r = zip3f::extract::run_with_progress(&sample, Some(&dest), &cancel, &mut |_| {}).unwrap();
    assert_eq!(r.files, 1);
    assert_eq!(r.bytes_out, 361666);
    assert!(dest.join("sample-1_1.webp").exists(), "解压产物应存在");
    assert_eq!(fs::metadata(dest.join("sample-1_1.webp")).unwrap().len(), 361666);

    // 单条目抽取（拖出引擎用）：字节应与整包解压一致
    let bytes = zip3f::extract::extract_entry_bytes(&sample, "sample-1_1.webp", None).unwrap();
    assert_eq!(bytes.len(), 361666, "rar 单条目抽取大小一致");
    assert_eq!(&bytes[..4], b"RIFF", "webp RIFF 魔数");
    assert_eq!(&bytes[8..12], b"WEBP", "webp WEBP 魔数");
}

#[test]
fn extract_entry_from_7z() {
    // 7z 单条目抽取（拖出引擎用）：样本缺省时跳过
    let sample = PathBuf::from("D:\\dev\\software\\7zip\\enc-7z.7z");
    if !sample.exists() {
        eprintln!("skip: 缺少 7z 样本");
        return;
    }
    let info = zip3f::extract::preview(&sample).unwrap();
    assert_eq!(info.format, zip3f::format::Format::SevenZ);
    // 加密 7z：无密码应返回密码相关错误，可识别
    let r = zip3f::extract::extract_entry_bytes(&sample, "doc.txt", None);
    assert!(r.is_err());
    let err = r.unwrap_err();
    assert!(
        zip3f::extract::is_wrong_password(&err)
            || err.to_string().contains("密码")
            || err.to_string().contains("PasswordRequired"),
        "无密码读取加密 7z 应报密码相关错误: {err}"
    );
}

#[test]
fn reject_password_for_non_zip() {
    let d = tmp_dir("nopw");
    let a = d.join("a.txt");
    fs::write(&a, "a").unwrap();
    let out = d.join("x.tar");
    let cancel = AtomicBool::new(false);
    let r = zip3f::compress::run_multi(
        &[a],
        Some(&out),
        Some("tar"),
        zip3f::Level::Balanced,
        Some("pw"),
        None,
        &cancel,
        &mut |_| {},
    );
    assert!(r.is_err(), "非 zip 格式设置密码应报错");
}

#[test]
fn append_files_to_zip_and_extract_entry() {
    let d = tmp_dir("append");
    let src = d.join("src");
    make_tree(&src);
    let out = d.join("app.zip");
    let cancel = AtomicBool::new(false);
    zip3f::compress::run_multi(
        &[src.clone()],
        Some(&out),
        Some("zip"),
        zip3f::Level::Balanced,
        None,
        None,
        &cancel,
        &mut |_| {},
    )
    .unwrap();

    // 追加两个新文件（含一个目录结构）
    let extra = d.join("extra.txt");
    fs::write(&extra, b"extra-content").unwrap();
    let dir = d.join("newdir");
    fs::create_dir_all(dir.join("inner")).unwrap();
    fs::write(dir.join("inner").join("c.txt"), b"ccc").unwrap();
    zip3f::extract::append_files_to_zip(&out, &[extra.clone(), dir.clone()]).unwrap();

    // 预览应包含原条目与新条目
    let info = zip3f::extract::preview(&out).unwrap();
    assert_eq!(info.files, 4, "原 2 文件 + 新增 2 文件");
    assert!(info.encrypted == Some(false), "追加后仍为未加密");

    // 原内容保持可解压
    let dest = d.join("out");
    zip3f::extract::run(&out, Some(&dest)).unwrap();
    assert_eq!(fs::read(dest.join("src").join("a.txt")).unwrap(), b"aaaaaaaaaa");
    assert_eq!(fs::read(dest.join("extra.txt")).unwrap(), b"extra-content");
    assert_eq!(fs::read(dest.join("newdir").join("inner").join("c.txt")).unwrap(), b"ccc");

    // 单条目抽取：原条目与新条目
    let bytes = zip3f::extract::extract_entry_bytes(&out, "extra.txt", None).unwrap();
    assert_eq!(bytes, b"extra-content");
    let bytes2 = zip3f::extract::extract_entry_bytes(&out, "src/sub/b.txt", None).unwrap();
    assert_eq!(bytes2, b"bbbbbbbbbbbbbbbbbbbb");

    // 加密 zip 不允许追加
    let enc = d.join("enc.zip");
    zip3f::compress::run_multi(
        &[src.clone()],
        Some(&enc),
        Some("zip"),
        zip3f::Level::Balanced,
        Some("123456"),
        None,
        &cancel,
        &mut |_| {},
    )
    .unwrap();
    let r = zip3f::extract::append_files_to_zip(&enc, &[extra]);
    assert!(r.is_err(), "加密 zip 追加应报错");
    assert!(r.unwrap_err().to_string().contains("加密"), "提示应说明加密不支持");
}

#[test]
fn extract_entry_from_tar() {
    let d = tmp_dir("entry");
    let src = d.join("src");
    make_tree(&src);
    let out = d.join("e.tar.gz");
    let cancel = AtomicBool::new(false);
    zip3f::compress::run_multi(
        &[src.clone()],
        Some(&out),
        Some("tar.gz"),
        zip3f::Level::Balanced,
        None,
        None,
        &cancel,
        &mut |_| {},
    )
    .unwrap();
    let bytes = zip3f::extract::extract_entry_bytes(&out, "src/a.txt", None).unwrap();
    assert_eq!(bytes, b"aaaaaaaaaa");
}
