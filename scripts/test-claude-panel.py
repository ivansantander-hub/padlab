#!/usr/bin/env python3
"""End-to-end check of the Claude panel against real Claude Code sessions.

Starts one Claude Code session per case in a temporary folder, with PadLab's own hooks, and the
ignored test `answers_a_real_claude_session`, which answers through the panel with pad buttons.
Uses a temporary HOME, so neither PadLab's settings nor Claude's are touched (Claude does remember
that it trusts the temporary folders). It sends a few short prompts to the smallest model.

    cargo test --no-run && cargo build && python3 scripts/test-claude-panel.py
"""
import fcntl, json, os, pty, re, select, shutil, signal, struct, subprocess, sys, tempfile
import termios, threading, time
from pathlib import Path

ROOT = Path(__file__).resolve().parent.parent
CONFIG = Path(os.environ.get("CLAUDE_CONFIG_DIR", Path.home() / ".claude"))
PADLAB = ROOT / "target/debug/padlab"
TOUCH = "Use the Bash tool to run exactly: touch a.txt . If it is denied, stop. Then say done."
CASES = {
    "approve": (TOUCH, lambda d, out: (d / "a.txt").exists()),
    "reject": (TOUCH, lambda d, out: not (d / "a.txt").exists()),
    "terminal": (TOUCH, lambda d, out: (d / "a.txt").exists()),
    "second_option": (
        'Use the AskUserQuestion tool to ask "Which color?" with the options Red and Blue. '
        "Then run nothing and reply only with the word PICKED- followed by my choice.",
        lambda d, out: "PICKED-Blue" in out,
    ),
}


def test_binary():
    built = subprocess.run(
        ["cargo", "test", "--no-run", "--message-format=json"],
        cwd=ROOT, capture_output=True, text=True, check=True,
    ).stdout
    found = [json.loads(line) for line in built.splitlines() if '"executable":"' in line]
    return [m["executable"] for m in found if m.get("profile", {}).get("test")][-1]


def run_case(name, binary, results):
    prompt, check = CASES[name]
    # Short: a Unix socket's path has a limit of about 100 characters.
    home = Path(tempfile.mkdtemp(prefix="pl", dir="/tmp"))
    project = home / "project"
    project.mkdir()
    (home / CONFIG.name).symlink_to(CONFIG)
    words = {"Stop": "stop", "UserPromptSubmit": "prompt", "PermissionRequest": "permission"}
    hooks = {
        event: [{"hooks": [{"type": "command", "timeout": 120,
                            "command": f'HOME={home} "{PADLAB}" notify {word}'}]}]
        for event, word in words.items()
    }
    (home / "settings.json").write_text(json.dumps({"hooks": hooks}))
    tester = subprocess.Popen(
        [binary, "--ignored", "--nocapture", "answers_a_real_claude_session"],
        env={**os.environ, "HOME": str(home), "PADLAB_TEST_STEPS": name},
        stdout=subprocess.PIPE, stderr=subprocess.STDOUT, text=True,
    )
    said = []
    threading.Thread(target=lambda: said.extend(iter(tester.stdout.readline, "")), daemon=True).start()
    pid, fd = pty.fork()
    if pid == 0:
        os.chdir(project)
        for key in list(os.environ):
            if key.startswith(("CLAUDE", "ORCA")) and key != "CLAUDE_CONFIG_DIR":
                del os.environ[key]
        os.environ["TERM"] = "xterm-256color"
        os.execvp("claude", ["claude", "--model", "haiku", "--setting-sources", "", "--settings",
                             str(home / "settings.json"), "--strict-mcp-config",
                             "--permission-mode", "default", prompt])
    fcntl.ioctl(fd, termios.TIOCSWINSZ, struct.pack("HHHH", 45, 130, 0, 0))
    out, trusted, answered, end = "", False, False, time.time() + 55
    while time.time() < end and tester.poll() is None:
        if select.select([fd], [], [], 0.1)[0]:
            try:
                out += os.read(fd, 65536).decode("utf8", "ignore")
            except OSError:
                break
        plain = re.sub(r"\x1b\[[0-9;?<>=]*[A-Za-z]", " ", out)
        if not trusted and "trust" in plain.lower() and "cancel" in plain:
            time.sleep(0.5)
            os.write(fd, b"\x1b[B")
            time.sleep(0.4)
            os.write(fd, b"\r")
            trusted = True
        if not answered and any("ANSWER IN TERMINAL" in line for line in said):
            time.sleep(1.5)
            os.write(fd, b"\r")
            answered = True
    try:
        code = tester.wait(timeout=5)
    except subprocess.TimeoutExpired:
        tester.kill()
        code = "timeout"
    os.kill(pid, signal.SIGTERM)
    text = re.sub(r"\x1b\[[0-9;?<>=]*[A-Za-z]", "", out)
    good = code == 0 and check(project, text)
    results[name] = (good, "" if good else f"test: {code}\n{''.join(said)[-900:]}\n{text[-700:]}")
    shutil.rmtree(home, ignore_errors=True)
    # Claude saves the conversation under its folder's name; `home` is unique, so this is ours.
    for saved in (CONFIG / "projects").glob(f"*{re.sub(r'[^A-Za-z0-9]', '-', home.name)}-project"):
        shutil.rmtree(saved, ignore_errors=True)


def main():
    binary, results = test_binary(), {}
    cases = sys.argv[1:] or list(CASES)
    threads = [threading.Thread(target=run_case, args=(c, binary, results)) for c in cases]
    for thread in threads:
        thread.start()
    for thread in threads:
        thread.join()
    for name in cases:
        good, why = results.get(name, (False, "crashed"))
        print(("ok    " if good else "FAIL  ") + name, why)
    sys.exit(not all(results.get(c, (False,))[0] for c in cases))


if __name__ == "__main__":
    main()
