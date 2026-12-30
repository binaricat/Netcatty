"""Exercise the release SFTP panes with a disposable OpenSSH endpoint."""
import argparse
import os
from pathlib import Path
import runpy
import subprocess


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("electron_checkout", type=Path)
    mode = parser.add_mutually_exclusive_group(required=True)
    mode.add_argument("--parents", action="store_const", const="--parents", dest="mode")
    mode.add_argument("--reconnect", action="store_const", const="--reconnect", dest="mode")
    mode.add_argument("--changed-port", action="store_const", const="--changed-port", dest="mode")
    mode.add_argument("--paths", action="store_const", const="--paths", dest="mode")
    mode.add_argument("--navigation-errors", action="store_const", const="--navigation-errors", dest="mode")
    mode.add_argument("--follow", action="store_const", const="--follow", dest="mode")
    mode.add_argument("--physical-path", action="store_const", const="--physical-path", dest="mode")
    mode.add_argument("--editor-chords", action="store_const", const="--editor-chords", dest="mode")
    for pending in ("--editor-pending", "--editor-pending-error", "--editor-closing-tab", "--editor-closing-modal",
                    "--editor-owner-main", "--editor-owner-peer", "--editor-owner-sftp", "--editor-owner-last-sftp"):
        mode.add_argument(pending, action="store_const", const=pending, dest="mode")
    options = parser.parse_args()

    lab = Path(__file__).resolve().parent
    fixture = runpy.run_path(str(lab / "remote-copy-x11.py"))
    with fixture["openssh"](log_sftp=options.mode.startswith("--editor-pending")) as (container, port, _, password):
        docker = fixture["docker"]
        docker("exec", "-u", "nctclone", container, "mkdir", "/home/nctclone/formal-dir")
        docker("exec", "-u", "nctclone", container, "touch", "/home/nctclone/formal-dir/child.txt")
        if options.mode == "--navigation-errors":
            docker("exec","-u","nctclone",container,"sh","-ec",
                   "cd && mkdir working locked history && touch proof.txt working/working-proof history/history-proof && chmod 000 locked")
        if options.mode.startswith("--editor-"):
            docker("exec", "-u", "nctclone", container, "sh", "-c", "echo ORIGINAL > /home/nctclone/proof.txt")
        if options.mode.startswith(("--editor-closing-", "--editor-owner-")):
            docker("exec", "-u", "nctclone", container, "sh", "-c", "echo SECOND > /home/nctclone/aaa-second.txt")
        if options.mode == "--physical-path":
            docker("exec","-u","nctclone",container,"sh","-ec",
                   "cd && mkdir -p path-source/copy-here path-target/child && ln -s ../path-target/child path-source/jump && "
                   "touch path-target/child/inside-link-marker path-source/source-marker path-target/target-marker && "
                   "printf A-body > path-source/shared.txt && printf B-body > path-target/shared.txt && "
                   "printf A > path-source/delete-only.txt && printf B > path-target/delete-only.txt")
        if options.mode == "--follow":
            docker("exec","-u","nctclone",container,"sh","-ec","cd && mkdir shell-a shell-b manual && touch shell-a/only-a shell-b/only-b manual/only-manual && echo original > draft.txt && cp draft.txt manual/draft.txt")
        if options.mode == "--paths":
            docker("exec","-u","nctclone",container,"mkdir","/home/nctclone/.secret-lab",
                   *[f"/home/nctclone/cap-lab-{i}" for i in range(10)])
        if options.mode == "--changed-port":
            with fixture["openssh"]() as (second, second_port, _, _):
                docker("exec", "-i", second, "chpasswd", input=f"nctclone:{password}\n")
                docker("exec", "-u", "nctclone", second, "touch", "/home/nctclone/new-endpoint.txt")
                subprocess.run(["xvfb-run", "-a", "node", str(lab / "sftp-recovery-reference.cjs"),
                                str(options.electron_checkout.resolve()), options.mode], check=True, env={
                    **os.environ, "NETCATTY_REFERENCE_CONTAINER":container, "NETCATTY_REFERENCE_SSH_PORT":str(port),
                    "NETCATTY_REFERENCE_SSH_PASSWORD":password, "NETCATTY_REFERENCE_CONTAINER_B":second,
                    "NETCATTY_REFERENCE_PORT_B":str(second_port)})
            return
        subprocess.run(
            [
                "xvfb-run", "-a", "node", str(lab / "sftp-recovery-reference.cjs"),
                str(options.electron_checkout.resolve()), options.mode,
            ],
            env={
                **os.environ,
                "NETCATTY_REFERENCE_SSH_PORT": str(port),
                "NETCATTY_REFERENCE_SSH_PASSWORD": password,
                "NETCATTY_REFERENCE_CONTAINER": container,
            },
            check=True,
        )


if __name__ == "__main__":
    main()
