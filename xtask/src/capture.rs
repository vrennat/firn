pub fn run(args: &[String]) -> Result<(), String> {
    let (name, options) = args.split_first().ok_or("expected a scene")?;
    let mut command = vec![
        "run",
        "--release",
        "-p",
        "firn-app",
        "--",
        "--capture",
        name,
    ];
    if !options.iter().any(|arg| arg == "--out") {
        command.extend([
            "--out",
            if name == "sled" {
                "evidence/3"
            } else {
                "evidence/6"
            },
        ]);
    }
    command.extend(options.iter().map(String::as_str));
    crate::run("cargo", &command)
}
