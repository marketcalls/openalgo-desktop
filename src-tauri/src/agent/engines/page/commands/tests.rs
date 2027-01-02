use super::*;

#[test]
fn a_path_is_quoted_for_the_shell_it_is_typed_in() {
    let unix = |path: &str| written(path, "auth login", false).0;
    assert_eq!(unix("/opt/bin/claude"), "/opt/bin/claude auth login");
    assert_eq!(unix("/a b/claude"), "'/a b/claude' auth login");
    assert_eq!(unix("/it's/$(x)"), r"'/it'\''s/$(x)' auth login");
    let (power, prompt) = written(r"C:\It's\claude.exe", "auth login", true);
    assert_eq!(power, r"& 'C:\It''s\claude.exe' auth login");
    assert_eq!(prompt.unwrap(), r#""C:\It's\claude.exe" auth login"#);
}
