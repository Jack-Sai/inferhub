//! 平台相关的进程终止。
//!
//! Windows 没有 POSIX 信号：控制台程序无法通过 `SIGINT` 通知。这里的"优雅"是
//! `taskkill /T`（请求终止整棵进程树），引擎若响应则自行退出；不响应时由上层
//! 超时兜底走 `/F` 强杀。Unix 侧用 `SIGINT` 单发给子进程，避免波及自身进程组。

#![allow(unused_variables)]

use std::process::Command;

#[cfg(windows)]
const CREATE_NO_WINDOW: u32 = 0x0800_0000;

/// 请求终止，给进程自己收尾的机会。返回是否成功发出请求。
pub fn terminate_soft(pid: u32) -> bool {
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        let result = Command::new("taskkill")
            .args(["/PID", &pid.to_string(), "/T"])
            .creation_flags(CREATE_NO_WINDOW)
            .output();
        return matches!(result, Ok(out) if out.status.success());
    }

    #[cfg(unix)]
    {
        // SAFETY: kill 只是发信号，参数是普通整型，无内存安全前置条件
        return unsafe { libc::kill(pid as i32, libc::SIGINT) } == 0;
    }

    #[allow(unreachable_code)]
    false
}

/// 强制终止整棵进程树，兜底路径。
pub fn terminate_hard(pid: u32) -> bool {
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        let result = Command::new("taskkill")
            .args(["/F", "/T", "/PID", &pid.to_string()])
            .creation_flags(CREATE_NO_WINDOW)
            .output();
        return matches!(result, Ok(out) if out.status.success());
    }

    #[cfg(unix)]
    {
        // SAFETY: 同 terminate_soft
        return unsafe { libc::kill(pid as i32, libc::SIGKILL) } == 0;
    }

    #[allow(unreachable_code)]
    false
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn 对不存在的进程终止请求不会崩溃() {
        // 用极大 PID 保证不存在，只验证调用路径安全
        let _ = terminate_soft(0x7FFF_FF00);
        let _ = terminate_hard(0x7FFF_FF00);
    }
}
