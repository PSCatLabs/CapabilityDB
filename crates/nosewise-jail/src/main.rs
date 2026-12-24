//! For tests: runs a program that the system kills as soon as it tries what is
//! denied, so an attempt cannot go unseen even if the program ignores errors.
//!
//! `nosewise-jail network|processes PROGRAM [ARGUMENT...]`
//!
//! `nosewise-jail try-network` and `try-processes` do what is denied. The tests
//! use them to see that the jail works.
//!
//! Linux uses seccomp, which needs no root and no installed tool. macOS uses
//! `sandbox-exec`.

#[cfg(any(target_os = "linux", target_os = "macos"))]
fn main() {
    use std::os::unix::process::CommandExt;

    let mut args = std::env::args_os().skip(1);
    let task = args.next().expect("a task");
    match task.to_str().expect("a task") {
        "try-network" => {
            // Refused or not, trying is what counts.
            let _ = std::net::TcpStream::connect("127.0.0.1:9");
        }
        "try-processes" => {
            // Threads are allowed, and this shows it.
            std::thread::spawn(|| println!("thread")).join().unwrap();
            let _ = std::process::Command::new("true").status();
        }
        denied => {
            let program = args.next().expect("a program");
            let error = jail(denied, &program).args(args).exec();
            panic!("cannot run {}: {error}", program.display());
        }
    }
}

#[cfg(not(any(target_os = "linux", target_os = "macos")))]
fn main() {
    panic!("only Linux and macOS are supported");
}

/// Limits this process. The program that replaces it inherits the limits.
#[cfg(target_os = "linux")]
fn jail(denied: &str, program: &std::ffi::OsStr) -> std::process::Command {
    use seccompiler::{
        SeccompAction, SeccompCmpArgLen, SeccompCmpOp, SeccompCondition, SeccompFilter, SeccompRule,
    };

    let install = |calls: Vec<(i64, Vec<SeccompRule>)>, action| {
        let arch = std::env::consts::ARCH.try_into().unwrap();
        let filter = SeccompFilter::new(
            calls.into_iter().collect(),
            SeccompAction::Allow,
            action,
            arch,
        );
        let program: seccompiler::BpfProgram = filter.unwrap().try_into().unwrap();
        seccompiler::apply_filter(&program).unwrap();
    };
    // Without rules a call always matches.
    let mut killed = Vec::new();
    match denied {
        // Any kind of socket. A name lookup needs one too, and io_uring can
        // make one without this call.
        "network" => killed.extend([
            (libc::SYS_socket, vec![]),
            (libc::SYS_io_uring_setup, vec![]),
        ]),
        "processes" => {
            // The flags of clone3 are out of a filter's reach. If it seems to
            // be missing, the C library uses clone.
            install(
                vec![(libc::SYS_clone3, vec![])],
                SeccompAction::Errno(libc::ENOSYS as u32),
            );
            let thread = libc::CLONE_THREAD as u64;
            let no_thread = SeccompCondition::new(
                0,
                SeccompCmpArgLen::Qword,
                SeccompCmpOp::MaskedEq(thread),
                0,
            );
            let rule = SeccompRule::new(vec![no_thread.unwrap()]).unwrap();
            killed.push((libc::SYS_clone, vec![rule]));
            #[cfg(target_arch = "x86_64")]
            killed.extend([(libc::SYS_fork, vec![]), (libc::SYS_vfork, vec![])]);
        }
        other => panic!("cannot deny {other}"),
    }
    install(killed, SeccompAction::KillProcess);
    std::process::Command::new(program)
}

#[cfg(target_os = "macos")]
fn jail(denied: &str, program: &std::ffi::OsStr) -> std::process::Command {
    let operation = match denied {
        "network" => "network*",
        "processes" => "process-fork",
        other => panic!("cannot deny {other}"),
    };
    let profile =
        format!("(version 1)(allow default)(deny {operation} (with send-signal SIGKILL))");
    let mut command = std::process::Command::new("/usr/bin/sandbox-exec");
    command.args(["-p", &profile]).arg(program);
    command
}
