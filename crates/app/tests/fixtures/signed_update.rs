// An installer stand-in signed with `tauri signer sign --app-version 9.9.9` using a
// throwaway key whose private half was discarded. Shared by the updater and release
// tests through `include!`; never use this key for releases.
const PAYLOAD: &[u8] = b"Diffwire test installer";
const SIGNED_VERSION: &str = "9.9.9";
const SIGNATURE: &str = "dW50cnVzdGVkIGNvbW1lbnQ6IHNpZ25hdHVyZSBmcm9tIHRhdXJpIHNlY3JldCBrZXkKUlVTT1lPN0FtNlFEcW1VOEhhM3dLMlg4bnVpTnRKTHdrRm9YMVlRUWpGUkdDWVArNEFjNU80Ym4xYnhHejlPVS9DZHJUc3NJMU1wanIxNERSa05zM3hhVVpKcVkyalYzaFFZPQp0cnVzdGVkIGNvbW1lbnQ6IHRpbWVzdGFtcDoxNzk3NjM5OTMwCWZpbGU6aW5zdGFsbGVyLmJpbgl2ZXJzaW9uOjkuOS45ClZ0R2FZZTBxMkFhQjFZSXpWMUJ6RFJycUdhcXdpaHB1dzRIek4ybUxRamI3N2JhS2xkenVYUWZxdDdaYUhXR1hMbDRvcVdjaHhQUTRFWVB6U2taaEJnPT0K";
const TEST_PUBKEY: &str = "dW50cnVzdGVkIGNvbW1lbnQ6IG1pbmlzaWduIHB1YmxpYyBrZXk6IEFBMDNBNDlCQzBFRTYwOEUKUldTT1lPN0FtNlFEcWpyNk5nYXAyRDdqWVk3c1JzMXBZOGJXY3J6Yk1BTGhCNTl2RklUeWZqV28K";
