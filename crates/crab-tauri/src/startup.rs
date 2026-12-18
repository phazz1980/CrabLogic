use std::ffi::OsString;
use std::path::PathBuf;

/// Explorer passes the selected file as an argument. Keep the native path intact.
pub fn project_arg(args: impl IntoIterator<Item = OsString>) -> Option<PathBuf> {
    args.into_iter().map(PathBuf::from).find(|path| {
        path.extension()
            .is_some_and(|ext| ext.eq_ignore_ascii_case("crab"))
    })
}

pub fn initial_project(
    args: impl IntoIterator<Item = OsString>,
    new_window: bool,
    recent: impl FnOnce() -> Option<PathBuf>,
) -> Option<PathBuf> {
    project_arg(args).or_else(|| if new_window { None } else { recent() })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn explicit_shell_path_wins_over_recent_and_portable_new_flag() {
        let path = PathBuf::from(r"D:\Мой проект\новый.CRAB");
        let args = ["--new".into(), "--no-gpu".into(), path.clone().into()];
        assert_eq!(
            initial_project(args, true, || panic!("recent used")),
            Some(path)
        );
    }

    #[test]
    fn missing_explicit_path_is_not_replaced_by_recent() {
        let path = PathBuf::from("nonexistent-project.crab");
        assert_eq!(
            initial_project([path.clone().into()], false, || panic!("recent used")),
            Some(path),
        );
    }

    #[test]
    fn new_and_example_skip_recent_but_plain_start_restores_it() {
        assert_eq!(
            initial_project(["--new".into(), "--example=pump".into()], true, || {
                panic!("recent used")
            }),
            None,
        );
        let last = PathBuf::from("last.crab");
        assert_eq!(
            initial_project(["--console".into()], false, || Some(last.clone())),
            Some(last)
        );
    }
}
