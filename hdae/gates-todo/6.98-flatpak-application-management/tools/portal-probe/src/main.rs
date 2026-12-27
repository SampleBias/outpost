//! Disposable VM feasibility probe, NOT an installed privileged entry point.
//! Runs pristine document services before application privilege finalization.
//! Functional proof only: local-process security review is NOT passed.
use outpost_platform::WorkspacePolicy;
use outpost_workspace::isolation::{
    IsolationPlan, apply, finalize_privileges, fork_pid_namespace_child, wait_for_namespace_child,
};
use std::{
    env, fs, io,
    os::unix::process::CommandExt,
    process::{Child, Command, Stdio},
    thread,
    time::{Duration, Instant},
};

struct Services(Vec<Child>);
impl Drop for Services {
    fn drop(&mut self) {
        for child in self.0.iter_mut().rev() {
            let _ = child.kill();
            let _ = child.wait();
        }
    }
}
fn user_command(program: &str) -> Command {
    let mut c = Command::new(program);
    c.env_clear()
        .env("PATH", "/usr/bin:/bin")
        .env("HOME", "/home/outpost")
        .env("XDG_RUNTIME_DIR", "/run/user/1000")
        .env("XDG_DATA_HOME", "/home/outpost/.local/share")
        .env("DBUS_SESSION_BUS_ADDRESS", "unix:path=/run/user/1000/bus")
        .env(
            "FLATPAK_USER_DIR",
            "/opt/outpost-flatpak-proof/installation",
        )
        .stdin(Stdio::null());
    // Single-threaded probe; fixed identity. No inherited privileged credentials.
    unsafe {
        c.pre_exec(|| {
            if libc::setgroups(0, std::ptr::null()) != 0
                || libc::setresgid(1000, 1000, 1000) != 0
                || libc::setresuid(1000, 1000, 1000) != 0
            {
                return Err(io::Error::last_os_error());
            }
            if libc::prctl(libc::PR_SET_PDEATHSIG, libc::SIGKILL) != 0 {
                return Err(io::Error::last_os_error());
            }
            Ok(())
        });
    }
    c
}
fn run() -> Result<(), Box<dyn std::error::Error>> {
    if unsafe { libc::getuid() } != 1000 || unsafe { libc::geteuid() } != 0 {
        return Err("disposable VM only: requires real UID 1000 / effective UID 0".into());
    }
    let args: Vec<_> = env::args().collect();
    let profile = args.get(1).ok_or("profile required")?;
    if !["sandboxed", "ephemeral"].contains(&profile.as_str()) {
        return Err("isolated profiles only".into());
    }
    let workspace: u32 = args.get(2).ok_or("workspace required")?.parse()?;
    let policy = WorkspacePolicy::parse(&format!(
        "version=3\nworkspace={workspace}\nprofile={profile}\nroot=blocked\nnetwork=disabled\ndisabled-capabilities=none\n"
    ))?;
    let plan = IsolationPlan::from_policy(&policy)?;
    apply(plan, workspace, policy.shares())?;
    eprintln!("probe: isolation applied");
    if let Some(pid) = fork_pid_namespace_child(true)? {
        finalize_privileges(plan)?;
        let status = wait_for_namespace_child(pid)?;
        if status != 0 {
            return Err(format!("namespace child status={status}").into());
        }
        return Ok(());
    }
    eprintln!("probe: PID namespace ready");
    fs::create_dir_all("/run/user/1000/portal-proof")?;
    fs::create_dir_all("/home/outpost/.local/share")?;
    for path in [
        c"/run/user/1000/portal-proof",
        c"/home/outpost/.local",
        c"/home/outpost/.local/share",
    ] {
        if unsafe { libc::chown(path.as_ptr(), 1000, 1000) } != 0 {
            return Err(io::Error::last_os_error().into());
        }
    }
    // The existing Sandboxed plan made /dev read-only. Temporarily prepare
    // this private mount, then restore its flags before any application runs.
    if plan.host_filesystem_read_only
        && unsafe {
            libc::mount(
                std::ptr::null(),
                c"/dev".as_ptr(),
                std::ptr::null(),
                libc::MS_REMOUNT | libc::MS_NOSUID | libc::MS_NOEXEC,
                std::ptr::null(),
            )
        } != 0
    {
        return Err(io::Error::last_os_error().into());
    }
    eprintln!("probe: private dev writable");
    // No application exists yet. Remove this node before finalizing app privileges.
    if unsafe {
        libc::mknod(
            c"/dev/fuse".as_ptr(),
            libc::S_IFCHR | 0o600,
            libc::makedev(10, 229),
        )
    } != 0
    {
        return Err(io::Error::last_os_error().into());
    }
    if unsafe { libc::chown(c"/dev/fuse".as_ptr(), 1000, 1000) } != 0 {
        return Err(io::Error::last_os_error().into());
    }
    eprintln!("probe: fuse node ready");
    fs::write(
        "/run/user/1000/portal-proof/bus.conf",
        r#"<busconfig>
<type>session</type><listen>unix:path=/run/user/1000/bus</listen>
<auth>EXTERNAL</auth><policy context="default"><allow user="1000"/>
<allow own="*"/><allow send_destination="*"/><allow receive_sender="*"/>
</policy></busconfig>"#,
    )?;
    let mut services = Services(Vec::new());
    services.0.push(
        user_command("/usr/bin/dbus-daemon")
            .args([
                "--nofork",
                "--config-file=/run/user/1000/portal-proof/bus.conf",
            ])
            .spawn()?,
    );
    let deadline = Instant::now() + Duration::from_secs(5);
    while !std::path::Path::new("/run/user/1000/bus").exists() {
        if Instant::now() > deadline {
            return Err("bus timeout".into());
        }
        thread::sleep(Duration::from_millis(20));
    }
    services
        .0
        .push(user_command("/usr/libexec/xdg-permission-store").spawn()?);
    services.0.push(
        user_command("/usr/libexec/xdg-document-portal")
            .arg("--verbose")
            .spawn()?,
    );
    let deadline = Instant::now() + Duration::from_secs(5);
    loop {
        if let Some(status) = services.0.last_mut().unwrap().try_wait()? {
            return Err(format!("portal exited {status}").into());
        }
        let mut stat: libc::statfs = unsafe { std::mem::zeroed() };
        if unsafe { libc::statfs(c"/run/user/1000/doc".as_ptr(), &mut stat) } == 0
            && stat.f_type == 0x65735546
        {
            break;
        }
        if Instant::now() > deadline {
            return Err("document mount timeout".into());
        }
        thread::sleep(Duration::from_millis(20));
    }
    fs::remove_file("/dev/fuse")?;
    if plan.host_filesystem_read_only
        && unsafe {
            libc::mount(
                std::ptr::null(),
                c"/dev".as_ptr(),
                std::ptr::null(),
                libc::MS_BIND
                    | libc::MS_REMOUNT
                    | libc::MS_RDONLY
                    | libc::MS_NOSUID
                    | libc::MS_NOEXEC,
                std::ptr::null(),
            )
        } != 0
    {
        return Err(io::Error::last_os_error().into());
    }
    println!("workspace={workspace} profile={profile} document mount ready; /dev/fuse removed");
    // The test client inherits exactly the existing root-blocked application plan.
    let mut test = Command::new("/usr/bin/python3");
    test.env_clear()
        .env("PATH", "/usr/bin:/bin")
        .env("HOME", "/home/outpost")
        .env("XDG_RUNTIME_DIR", "/run/user/1000")
        .env("DBUS_SESSION_BUS_ADDRESS", "unix:path=/run/user/1000/bus")
        .env(
            "FLATPAK_USER_DIR",
            "/opt/outpost-flatpak-proof/installation",
        )
        .args([
            "/opt/outpost-flatpak-proof/check-documents.py",
            &workspace.to_string(),
        ]);
    unsafe {
        test.pre_exec(move || finalize_privileges(plan));
    }
    let status = test.status()?;
    if !status.success() {
        return Err(format!("document checks failed: {status}").into());
    }
    drop(services);
    Ok(())
}
fn main() {
    if let Err(e) = run() {
        eprintln!("portal-probe: {e}");
        std::process::exit(1);
    }
}
