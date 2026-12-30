# jq -es -f linux-package-transition.jq OLD.json NEW.json
def check($ok; $message): if $ok then . else error($message) end;
def baseline:
  check(.ownership["opt/Netcatty/netcatty"][0] == "-rwxr-xr-x" and
        .ownership[.desktop_file][0] == "-rw-r--r--" and
        (.desktop | index("Exec=/opt/Netcatty/netcatty %U") != null); "launcher missing") |
  check(all(.ownership | to_entries[];
    (.key | test("^(opt(/Netcatty(/.*)?)?|usr(/share(/(icons(/.*)?|applications(/netcatty.desktop)?))?)?|\\.(INSTALL|PKGINFO|MTREE))$")) and
    (.value[0] | test("^[-d]")) and .value[1:] == ["0","0"]); "review package paths or owners") |
  check((.scripts | length > 0) and (.scripts | test("/home/|/root/|\\$HOME|XDG_|\\.config/|\\.local/"; "i") | not); "review profile references") |
  if .package | endswith(".rpm") then
    check(.triggers == "" and .file_triggers == "" and (.requires | length > 0) and
          (.rpm_owners | length) == (.ownership | length) and all(.rpm_owners[]; endswith(" root:root ")); "review RPM metadata")
  else check((.package_info | length > 0) and (.package | endswith(".pacman")); "expected Pacman metadata") end;
check(length == 2; "expected two reports") | map(baseline) |
.[0] as $a | .[1] as $b |
check(($a.package | split("-linux-")[1]) == ($b.package | split("-linux-")[1]) and $a.package != $b.package; "wrong pair") |
check(all(["requires","package_info","scripts","desktop_content","needed"][]; $a[.] == $b[.]); "review dependency, desktop or hook change") |
check(all($a.ownership | keys[]; . as $k | $b.ownership[$k] == null or $a.ownership[$k] == $b.ownership[$k]); "shared file changed mode or owner") |
{from:$a.package, to:$b.package, added:(($b.ownership|keys)-($a.ownership|keys)), removed:(($a.ownership|keys)-($b.ownership|keys))}
