"""The ear starting at login: python ear/test_login.py (Talk's or the ear's Python). Writes only to a
temporary folder and a test key under HKEY_CURRENT_USER\\Software\\HekatonTest, removed at the end."""
import json, os, sys, tempfile
from pathlib import Path
sys.path.insert(0, str(Path(__file__).parent))
import ear

tmp = Path(tempfile.mkdtemp()); state = tmp / "hekaton"; state.mkdir(); home = tmp / "ear"
assert not ear.login_wanted(state, home), "no setup yet: never"
(state / "config.json").write_text(json.dumps({"voice": False}))
assert not ear.login_wanted(state, home), "said no to voice"
(state / "config.json").write_text(json.dumps({"voice": True}))
assert ear.login_wanted(state, home), "said yes to voice in setup"

plist = tmp / "LaunchAgents" / "com.basecut.hekaton-ear.plist"
assert "starts at each login" in ear.at_login(True, mac=True, plist=plist, home=home)
x = plist.read_text(); assert "<key>RunAtLoad</key><true/>" in x and "ear.py</string>" in x, x
assert not ear.login_wanted(state, home), "decided once: the ear never adds itself again"
ear.at_login(False, mac=True, plist=plist, home=home)
assert not plist.exists() and json.loads((home / "login.json").read_text()) == {"at_login": False}

if os.name == "nt":
    import winreg
    key = r"Software\HekatonTest\Run"
    try:
        ear.at_login(True, mac=False, run_key=key, home=home)
        with winreg.OpenKey(winreg.HKEY_CURRENT_USER, key) as k:
            cmd = winreg.QueryValueEx(k, ear.RUN_NAME)[0]
        assert cmd.endswith('ear.py"') or cmd.endswith("ear.py"), cmd
        assert "pythonw.exe" in cmd or "python" in cmd.lower(), cmd
        ear.at_login(False, mac=False, run_key=key, home=home)
        ear.at_login(False, mac=False, run_key=key, home=home)  # twice is fine
        with winreg.OpenKey(winreg.HKEY_CURRENT_USER, key) as k:
            try:
                winreg.QueryValueEx(k, ear.RUN_NAME); raise AssertionError("still there")
            except FileNotFoundError:
                pass
    finally:
        for sub in (key, r"Software\HekatonTest"):
            try:
                winreg.DeleteKey(winreg.HKEY_CURRENT_USER, sub)
            except OSError:
                pass
print("login parts pass")
