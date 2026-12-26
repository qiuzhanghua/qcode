//! Platform backends that keep an API key out of a command line.
//!
//! `api_key_command` is stored in the config file and replayed later, so it
//! must never carry the secret: `argv` is readable by every process of the
//! same user (`ps`, WMI `Win32_Process.CommandLine`). Linux already feeds
//! `secret-tool` through stdin; macOS writes through the Security framework
//! and Windows through `CredWriteW` with the secret piped into PowerShell.

/// The `Add-Type` C# shim shared by the Windows read and write scripts.
///
/// It is embedded in a PowerShell single-quoted string, so it must not contain
/// a single quote or a newline.
#[cfg(any(target_os = "windows", test))]
const WINDOWS_CREDENTIAL_SHIM: &str = "Add-Type -TypeDefinition 'using System;using System.Runtime.InteropServices;\
     public class QCred{[DllImport(\"Advapi32.dll\",EntryPoint=\"CredReadW\",CharSet=CharSet.Unicode)]\
     public static extern bool CredRead(string t,int ty,int fl,out IntPtr p);\
     [DllImport(\"Advapi32.dll\",EntryPoint=\"CredWriteW\",CharSet=CharSet.Unicode)]\
     public static extern bool CredWrite(ref C c,int fl);\
     [DllImport(\"Advapi32.dll\",EntryPoint=\"CredDeleteW\",CharSet=CharSet.Unicode)]\
     public static extern bool CredDelete(string t,int ty,int fl);\
     [StructLayout(LayoutKind.Sequential)]public struct C{public int Flags;public int Type;\
     public IntPtr TargetName;public IntPtr Comment;public long LastWritten;\
     public int CredentialBlobSize;public IntPtr CredentialBlob;public int Persist;\
     public int AttributeCount;public IntPtr Attributes;public IntPtr TargetAlias;\
     public IntPtr UserName;}\
     [DllImport(\"Advapi32.dll\")]static extern void CredFree(IntPtr p);\
     public static string Get(string t){IntPtr p;if(!CredRead(t,1,0,out p))return null;\
     var c=(C)Marshal.PtrToStructure(p,typeof(C));if(c.CredentialBlobSize==0){CredFree(p);return \"\";}\
     var b=new byte[c.CredentialBlobSize];Marshal.Copy(c.CredentialBlob,b,0,c.CredentialBlobSize);\
     CredFree(p);return System.Text.Encoding.Unicode.GetString(b);}\
     public static bool Set(string t,string u,string s){var b=System.Text.Encoding.Unicode.GetBytes(s);\
     var c=new C();c.Type=1;c.Persist=2;c.TargetName=Marshal.StringToCoTaskMemUni(t);\
     c.UserName=Marshal.StringToCoTaskMemUni(u);c.CredentialBlob=Marshal.AllocCoTaskMem(b.Length);\
     Marshal.Copy(b,0,c.CredentialBlob,b.Length);c.CredentialBlobSize=b.Length;\
     bool ok=CredWrite(ref c,0);Marshal.FreeCoTaskMem(c.TargetName);Marshal.FreeCoTaskMem(c.UserName);\
     Marshal.FreeCoTaskMem(c.CredentialBlob);return ok;}\
     public static bool Del(string t){return CredDelete(t,1,0);}\
     }';";

/// Renders `value` as a PowerShell single-quoted literal, doubling embedded
/// quotes so a provider name cannot break out of the string.
#[cfg(any(target_os = "windows", test))]
pub(crate) fn ps_single_quoted(value: &str) -> String {
    format!("'{}'", value.replace('\'', "''"))
}

/// One-line PowerShell command that prints a generic credential's blob to
/// stdout (the API key).
///
/// It lands verbatim in `api_key_command` — one argv per line — so it must
/// contain no newline; the kernel runs `powershell -NoProfile -Command
/// <script>` and reads the output as the key.
#[cfg(any(target_os = "windows", test))]
pub(crate) fn windows_credential_read_script(target: &str) -> String {
    format!(
        "{WINDOWS_CREDENTIAL_SHIM} [QCred]::Get({})",
        ps_single_quoted(target)
    )
}

/// One-line PowerShell command that stores `user`'s secret for `target`
/// in the generic credential store, reading the secret from stdin.
///
/// Nothing secret appears in the command line: the caller pipes the key into
/// the child's stdin and the script trims it with `.Trim()`.
#[cfg(any(target_os = "windows", test))]
pub(crate) fn windows_credential_write_script(target: &str, user: &str) -> String {
    format!(
        "{WINDOWS_CREDENTIAL_SHIM} $v=[Console]::In.ReadToEnd();\
         $ok=[QCred]::Set({},{},$v.Trim());exit ([int](-not $ok))",
        ps_single_quoted(target),
        ps_single_quoted(user),
    )
}

/// One-line PowerShell command that drops the generic credential written by
/// [`windows_credential_write_script`].
///
/// Nothing calls it yet: the round-trip test uses it as the cleanup step, and
/// it stays here so a future "forget key" action has a matching delete path.
#[cfg(any(target_os = "windows", test))]
#[allow(dead_code)]
pub(crate) fn windows_credential_delete_script(target: &str) -> String {
    format!(
        "{WINDOWS_CREDENTIAL_SHIM} [QCred]::Del({}) | Out-Null",
        ps_single_quoted(target)
    )
}

/// Keychain access on macOS now lives in `qcode-kernel::keychain::macos`.
///
/// 它从 GUI 挪进 kernel，是因为**读取**也走它了：`config::key_from_command`
/// 现在把 `security find-generic-password` 形态读 key 请求接到进程内，于是
/// 同一个 Security framework 封装横跨两个 crate，留在 GUI 里 kernel 就用不上。
#[cfg(target_os = "macos")]
pub(crate) use qcode_kernel::keychain::macos;
