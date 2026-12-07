# Running several tasks at once

Hekaton uses a computer the way a person does: it looks at the one screen of the session it runs in and uses that session's mouse and keyboard. Two tasks on one screen would fight over the same pointer and the same window in front, so one screen runs one task at a time. The screen must also be signed in and unlocked: on a locked screen nothing reaches the apps, and `hekaton doctor` says so.

To run tasks side by side, give each task its own computer. A virtual machine (VM) is the cheapest way.

## The recipe

1. Make one VM per task you want to run at the same time. On Windows, Hyper-V works on Windows 10 or 11 Pro. On a Mac, Apple's Virtualization framework (UTM, Parallels, VMware Fusion) runs macOS and Windows on Arm guests; macOS allows 2 macOS VMs at a time on one Mac.
2. In each VM: install Hekaton with the normal one-line installer, run `hekaton acknowledge` and set the allowed apps, sign in to the desktop and leave it unlocked. Turn off the screen lock and sleep inside the VM.
3. Start the daemon inside the signed-in desktop session at log-on, so it can see that desktop. On Windows, a shortcut to `hekaton.exe start` in the Startup folder does it. On macOS the installer's LaunchAgent already does it.
4. Connect each agent to its own VM. Either run the agent inside the VM, or run Hekaton's MCP server there over SSH from the host. The MCP command for one agent is then:

   ```
   ssh you@vm1 hekaton mcp
   ```

   The `hekaton mcp` process started over SSH talks to the daemon already running in that VM's desktop session on 127.0.0.1, with the same user's token. Nothing listens on the network except SSH.

5. Run `hekaton doctor` in each VM once. It names the VM's guest tools when it sees them and warns when the lock screen is showing.

## What this costs

Each VM needs its own memory (plan on 4 GB or more for a Windows guest) and its own app sign-ins. Pictures and clicks stay inside each VM, so one task cannot see or touch another.

## What does not work

- Two agents on one daemon, or two daemons in one desktop session. They share one mouse and one keyboard.
- A daemon started outside the signed-in desktop (a Windows service, or a process started straight from an SSH session with no daemon running yet). It cannot see or reach that desktop.
- Listening on the network instead of SSH is possible (`bind` plus `allow_remote_bind`, see SECURITY.md), but then the token is the only thing between the network and the VM's desktop. Prefer SSH.
