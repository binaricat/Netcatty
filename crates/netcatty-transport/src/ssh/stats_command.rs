//! Shared POSIX collectors. Keep both SSH commands below the Dropbear limit.
macro_rules! darwin_metrics { () => { concat!(
        r#"loadavg=$(sysctl -n vm.loadavg 2>/dev/null | tr -d '{}' | awk '{print $1,$2,$3}'); "#,
        r#"cores=$(sysctl -n hw.logicalcpu 2>/dev/null || echo "1"); "#,
        r#"pagesize=$(sysctl -n hw.pagesize 2>/dev/null || echo "4096"); "#,
        r#"memsize=$(sysctl -n hw.memsize 2>/dev/null || echo "0"); "#,
        r#"cpupct=$(ps -A -o %cpu= 2>/dev/null | awk -v c="$cores" '{s+=$1} END{if(c<=0)c=1;s=s/c;if(s<0)s=0;if(s>100)s=100;printf "%.0f",s}'); "#,
        r#"vmmem=$(vm_stat 2>/dev/null | awk -v ps="$pagesize" '/^Pages free:/{gsub(/[^0-9]/,"",$NF);free=$NF+0} /^Pages speculative:/{gsub(/[^0-9]/,"",$NF);spec=$NF+0} /^Pages inactive:/{gsub(/[^0-9]/,"",$NF);inact=$NF+0} /^Pages purgeable:/{gsub(/[^0-9]/,"",$NF);purg=$NF+0} END{mfree=int((free+spec)*ps/1048576);mcached=int((inact+purg)*ps/1048576);printf "%d %d",mfree,mcached}'); "#,
        r#"memtotal=$(echo "$memsize" | awk '{printf "%d",$1/1048576}'); "#,
        r#"memfree=$(echo "$vmmem" | awk '{print $1}'); "#,
        r#"memcached=$(echo "$vmmem" | awk '{print $2}'); "#,
        r#"swapraw=$(sysctl vm.swapusage 2>/dev/null); "#,
        r#"swaptotal=$(echo "$swapraw" | awk '{for(i=1;i<=NF;i++){if($i=="total"&&$(i+1)=="="){v=$(i+2);m=1;if(v~/G/)m=1024;gsub(/[MmGg]/,"",v);st=v*m}};printf "%.0f",st+0}'); "#,
        r#"swapused=$(echo "$swapraw" | awk '{for(i=1;i<=NF;i++){if($i=="used"&&$(i+1)=="="){v=$(i+2);m=1;if(v~/G/)m=1024;gsub(/[MmGg]/,"",v);su=v*m}};printf "%.0f",su+0}'); "#,
        r#"swapfree=$(echo "$swaptotal $swapused" | awk '{printf "%.0f",$1-$2}'); "#,
        r#"procs=$(ps -A -o pid= -o %mem= -o comm= 2>/dev/null | sort -k2 -rn | head -10 | awk '{gsub(/[;|]/,"_",$3);printf "%s;%.1f;%s,",$1,$2,$3}' | sed 's/,$//'); "#,
        r#"mounts=$(mount 2>/dev/null || true); "#,
        r#"disks=$({ printf "%s\n" "$mounts"; printf "__NETCATTY_DF__\n"; df -kP 2>/dev/null; } | awk '$0=="__NETCATTY_DF__"{in_df=1;next} !in_df{if(index($1,"/dev/disk")==1&&(index($0,"(apfs,")||index($0,"(apfs)"))){key=$1;sub(/s[0-9].*$/,"",key);capacity[$1]="apfs:" key}next} $1=="Filesystem"{next} index($1,"/dev/")==1{m=$6;if(m=="/"||index(m,"/Volumes/")==1){t=$2/1048576;key=(($1 in capacity)?capacity[$1]:$1);if(key~/^apfs:/){u=($2-$4)/1048576;p=(t>0?int(u*100/t+0.5):0)}else{u=$3/1048576;p=$5;gsub(/%/,"",p)}gsub(/\|/,"/",m);gsub(/\|/,"/",key);printf "%s:%.6f:%.6f:%s:%.6f:%s,",m,u,t,p,$4/1048576,key}}' | sed 's/,$//'); "#,
    ) }; }
macro_rules! linux_processes { () => { concat!(
        r#"procs=$(if procraw=$(ps -eo pid,%mem,comm --sort=-%mem 2>/dev/null); then printf "%s\n" "$procraw" | awk 'NR>1 && NR<=11 {gsub(/[;|]/, "_", $3); printf "%s;%.1f;%s,", $1, $2, $3}' | sed 's/,$//'; elif topraw=$(top -b -n 1 2>/dev/null); then printf "%s\n" "$topraw" | awk '$1=="PID"{for(i=1;i<=NF;i++){if($i=="%VSZ")mc=i;else if($i=="COMMAND")cc=i}next} $1~/^[0-9]+$/&&mc&&cc{p=$mc;gsub(/%/,"",p);c=$cc;gsub(/[;|]/,"_",c);print p ";" $1 ";" c}' | sort -t ';' -k1,1rn | head -10 | awk -F';' '{printf "%s;%.1f;%s,",$2,$1,$3}' | sed 's/,$//'; fi); "#,
    ) }; }
macro_rules! linux_mounts { () => { concat!(
        r#"disks=$({ LC_ALL=C mount 2>/dev/null; printf "__NETCATTY_DF__\n"; LC_ALL=C df -kPT 2>/dev/null || LC_ALL=C df -kP 2>/dev/null; } | awk '$0=="__NETCATTY_DF__"{in_df=1;next} !in_df{o=index($0," on ");if(o>1){r=substr($0,o+4);tm=index(r," type ");if(tm>1){mp=substr(r,1,tm-1);ft=substr(r,tm+6);sub(/[[:space:]].*$/,"",ft);mt[mp]=ft}}next} $1=="Filesystem"{ht=($2=="Type");next} NF>0{src=$1;if(ht){ft=$2;tk=$3;uk=$4;ak=$5;pct=$6;mp=$7}else{ft="";tk=$2;uk=$3;ak=$4;pct=$5;mp=$6};if((ft==""||ft=="-")&&(mp in mt))ft=mt[mp];if(mp=="")next;if(src~/^\/dev\/loop/&&mp!="/")next;if(mp!="/"&&mp~/^\/(etc|proc|sys|dev|snap)(\/|$)/)next;if(mp!="/"&&src~/^(overlay|overlayfs)(\/|$|:)/)next;fl=tolower(ft);sl=tolower(src);if(fl~/^(fuse|rclone|sshfs|s3fs|gcsfuse|mergerfs|unionfs|unionfs-fuse|nfs|nfs4|cifs|smb|smb3|smbfs|afs|ceph|cephfs|glusterfs)/||fl~/clouddrive/)next;pt=(fl!=""&&fl!="-")?fl:sl;if(mp!="/"&&pt~/^(tmpfs|shm|devtmpfs|udev|none|proc|sysfs|cgroup|cgroup2|devpts|mqueue|hugetlbfs|debugfs|tracefs|securityfs|pstore|bpf|fusectl|configfs|ramfs|rpc_pipefs|binfmt_misc|efivarfs)$/)next;t=tk/1048576;u=uk/1048576;if(t<=0)next;gsub(/%/,"",pct);if(pct!~/^[0-9]+$/)pct="";gsub(/\|/,"/",mp);gsub(/\|/,"/",src);meta=src;if(ft!=""&&ft!="-")meta="fs="ft":"src;printf "%s:%.6f:%.6f:%s:%.6f:%s,",mp,u,t,pct,ak/1048576,meta}' | sed 's/,$//'); "#,
    ) }; }

macro_rules! darwin_interfaces { () => {
        r#"net=$(netstat -ibn 2>/dev/null | awk 'NR==1{for(i=1;i<=NF;i++){if($i=="Ibytes")ib=i;if($i=="Obytes")ob=i}next} ib&&ob&&$1~/^[[:alpha:]]/&&$1!~/^lo/&&$0~/<Link#/{name=$1;gsub(/[*|]/,"",name);rx=$(ib)+0;tx=$(ob)+0;if(rx>0||tx>0){seen[name]=rx ":" tx}} END{for(name in seen)printf "%s:%s,",name,seen[name]}' | sed 's/,$//'); "#
    }; }
macro_rules! linux_interfaces { () => {
        r#"net=$(awk 'NR>2 {gsub(/^[ \t]+/, ""); split($0, a, ":"); iface=a[1]; gsub(/\|/, "", iface); if(iface != "lo" && iface !~ /^veth/ && iface !~ /^docker/ && iface !~ /^br-/) {split(a[2], b); printf "%s:%s:%s,", iface, b[1], b[9]}}' /proc/net/dev 2>/dev/null | sed 's/,$//' || echo ""); "#
    }; }
/// Bounded POSIX command for Overview live telemetry (Linux + Darwin, Dropbear-safe < 9 KB).
pub fn overview_stats_command_posix() -> &'static str {
    concat!(
        r#"ostype=$(uname -s 2>/dev/null || echo "Unknown"); "#,
        r#"if [ "$ostype" = "Darwin" ]; then "#,
        darwin_metrics!(),
        darwin_interfaces!(),
        r#"hostname_value=$(hostname 2>/dev/null || uname -n 2>/dev/null || echo ""); "#,
        r#"osname=$(printf "%s %s" "$(sw_vers -productName 2>/dev/null)" "$(sw_vers -productVersion 2>/dev/null)" | sed 's/[[:space:]]*$//'); "#,
        r#"kernel=$(uname -r 2>/dev/null || echo ""); "#,
        r#"bootsec=$(sysctl -n kern.boottime 2>/dev/null | awk -F'[ ,]+' '{for(i=1;i<=NF;i++){if($i=="sec"){print $(i+2);exit}}}'); "#,
        r#"nowsec=$(date +%s 2>/dev/null || echo "0"); "#,
        r#"uptime=$(awk -v n="$nowsec" -v b="$bootsec" 'BEGIN{if(n>0&&b>0)printf "%.0f",n-b}'); "#,
        r#"printf "CPU:%s|CORES:%s|MEMINFO:%s %s 0 %s %s %s|PROCS:%s|DISKS:%s|NET:%s|HOST:%s|OS:%s|KERNEL:%s|UPTIME:%s|LOAD:%s\n" "$cpupct" "$cores" "$memtotal" "$memfree" "$memcached" "$swaptotal" "$swapfree" "$procs" "$disks" "$net" "$hostname_value" "$osname" "$kernel" "$uptime" "$loadavg"; "#,
        r#"elif [ "$ostype" = "Linux" ]; then "#,
        r#"cores=$(nproc 2>/dev/null || grep -c "^processor" /proc/cpuinfo 2>/dev/null || echo "1"); "#,
        r#"cpuraw=$(awk '/^cpu / {total=0; for(i=2;i<=NF;i++) total+=$i; printf "%d %d", total, $5}' /proc/stat 2>/dev/null || echo ""); "#,
        r#"percoreraw=$(awk '/^cpu[0-9]/ {total=0; for(i=2;i<=NF;i++) total+=$i; printf "%d:%d,", total, $5}' /proc/stat 2>/dev/null | sed 's/,$//' || echo ""); "#,
        r#"meminfo=$(awk '/^MemTotal:/{t=$2} /^MemFree:/{f=$2} /^Buffers:/{b=$2} /^Cached:/{c=$2} /^SReclaimable:/{s=$2} /^SwapTotal:/{st=$2} /^SwapFree:/{sf=$2} END{printf "%d %d %d %d %d %d", t/1024, f/1024, b/1024, (c+s)/1024, st/1024, sf/1024}' /proc/meminfo 2>/dev/null || echo ""); "#,
        linux_processes!(),
        linux_interfaces!(),
        r#"diskio=$(if [ -r /proc/uptime ]; then awk '{printf "%s;",$1}' /proc/uptime; for d in /sys/block/*; do [ -e "$d/device" ] && [ -r "$d/stat" ] || continue; awk -v path="$d" 'NF>=7 {n=split(path,a,"/");printf "%s:%s:%s,",a[n],$3,$7}' "$d/stat"; done; fi); "#,
        linux_mounts!(),
        r#"hostname_value=$(hostname 2>/dev/null || uname -n 2>/dev/null || echo ""); "#,
        r#"osname=$(awk -F= '/^PRETTY_NAME=/{gsub(/[|"]/,"",$2);print $2;exit}' /etc/os-release 2>/dev/null || uname -s 2>/dev/null || echo ""); "#,
        r#"kernel=$(uname -r 2>/dev/null || echo ""); "#,
        r#"uptime=$(awk '{printf "%.0f",$1}' /proc/uptime 2>/dev/null || echo ""); "#,
        r#"loadavg=$(awk '{print $1" "$2" "$3}' /proc/loadavg 2>/dev/null || echo ""); "#,
        r#"printf "CPURAW:%s|CORES:%s|PERCORERAW:%s|MEMINFO:%s|PROCS:%s|NET:%s|DISKIO:%s|DISKS:%s|HOST:%s|OS:%s|KERNEL:%s|UPTIME:%s|LOAD:%s\n" "$cpuraw" "$cores" "$percoreraw" "$meminfo" "$procs" "$net" "$diskio" "$disks" "$hostname_value" "$osname" "$kernel" "$uptime" "$loadavg"; "#,
        r#"else echo "UNSUPPORTED_OS:$ostype"; fi"#,
    )
}


pub(super) const TERMINAL_STATS: &str = concat!(
    r#"if [ "$(uname -s)" = Darwin ]; then "#,
    darwin_metrics!(),
    darwin_interfaces!(),
    r#"printf "LOAD %s\n" "$loadavg"; "#,
    r#"printf "CPU_PCT %s %s\nMEM_MB %s %s 0 %s %s %s\n" "$cpupct" "$cores" "$memtotal" "$memfree" "$memcached" "$swaptotal" "$swapfree"; "#,
    r#"else

awk 'NR==1 {print "FD",$1,$2,$3}' /proc/sys/fs/file-nr 2>/dev/null || true
awk '/^cpu / {print "CPU",$2,$3,$4,$5,$6,$7,$8,$9,$10,$11} /^cpu[0-9]/ {n=0;for(i=2;i<=NF;i++)n+=$i;printf "CORE %s %.0f %s\n",$1,n,$5}'  /proc/stat 2>/dev/null || true
awk '/MemTotal:|MemAvailable:|MemFree:|Buffers:|Cached:|SReclaimable:|SwapTotal:|SwapFree:/ {print "MEM",$1,$2}' /proc/meminfo 2>/dev/null || true
df -kP / 2>/dev/null | awk 'NR==2 {print "DISK",$2,$3}' || true
awk '{print "UP",$1}' /proc/uptime 2>/dev/null || true
awk '{print "LOAD",$1,$2,$3}' /proc/loadavg 2>/dev/null || true
if command -v nvidia-smi >/dev/null 2>&1 && gpucsv=$(timeout -s KILL 2 nvidia-smi --query-gpu=index,name,utilization.gpu,memory.used,memory.total --format=csv,noheader,nounits 2>/dev/null); then
    printf '%s\n' "$gpucsv" | awk '{print "GPU",$0}'
fi
"#,
    linux_processes!(),
    linux_interfaces!(),
    linux_mounts!(),
    r#"fi
printf "PROCS %s\nDISKS %s\nIFACES %s\n" "$procs" "$disks" "$net"
"#,
);

#[cfg(test)]
mod tests {
    use super::*;
    use crate::ssh::{NetCpuSample, parse_server_stats};

    #[cfg(target_os = "macos")]
    #[test]
    fn darwin_terminal_and_overview_report_load_and_available_space() {
        for script in [TERMINAL_STATS, overview_stats_command_posix()] {
            assert!(script.len() < 8000, "{}", script.len());
            let output = std::process::Command::new("/bin/sh").args(["-c", script]).output().unwrap();
            assert!(output.status.success());
            let sample = String::from_utf8(output.stdout).unwrap();
            let load = sample.split_once("LOAD ").or_else(|| sample.split_once("LOAD:")).unwrap().1;
            let values = load.lines().next().unwrap().split_whitespace()
                .map(|v| v.parse::<f32>().unwrap()).collect::<Vec<_>>();
            assert_eq!(values.len(), 3);
            if script != TERMINAL_STATS {
                let mounts = sample.split_once("DISKS:").unwrap().1.split('|').next().unwrap();
                assert!(netcatty_domain::system_disk::parse_mounts(mounts).iter()
                    .any(|d| d.mount_point == "/" && d.available_gb.is_some()));
            }
            if script == TERMINAL_STATS {
                let parsed = parse_server_stats(&sample, None);
                assert_eq!(parsed.load_avg.as_slice(), values.as_slice());
                assert!(parsed.disks.iter().any(|d| d.mount_point == "/" && d.available_gb.is_some()));
            }
        }
    }

    #[test]
    fn detailed_server_stats_bound_new_interfaces_and_counter_resets() {
        let mut prev = NetCpuSample::default();
        let first = parse_server_stats("IFACES en0:1000:3000,removed:100:200", Some(&mut prev));
        assert_eq!(first.net_interfaces[0], ("en0".into(), 0, 0));
        prev.timestamp = Some(std::time::Instant::now() - std::time::Duration::from_secs(2));
        let next = parse_server_stats("IFACES en0:1020:1,added:8000:8000", Some(&mut prev));
        assert_eq!(next.net_interfaces, vec![("en0".into(), 10, 0), ("added".into(), 0, 0)]);
        assert_eq!(next.net_rx_bytes_per_sec, 10);
        assert_eq!(next.net_tx_bytes_per_sec, 0);
        assert!(!prev.interfaces.contains_key("removed"));
    }

    #[test]
    fn detailed_server_stats_preserve_core_identity_memory_and_mounts() {
        assert!(TERMINAL_STATS.len() < 8000);
        let mut prev = NetCpuSample::default();
        let first = parse_server_stats("CORE cpu0 100 20\nCORE cpu2 120 60", Some(&mut prev));
        assert_eq!(first.cpu_per_core, vec![0., 0.]);
        let raw = "CORE cpu1 140 90\nCORE cpu2 220 85\n\
            MEM MemTotal: 16000\nMEM MemFree: 2000\nMEM MemAvailable: 9000\n\
            MEM Buffers: 1000\nMEM Cached: 3000\nMEM SReclaimable: 1000\n\
            MEM SwapTotal: 1024\nMEM SwapFree: 256\nPROCS 30;4.6;/bin/test,2;3.4;worker\n\
            DISKS /:2:8:25:fs=ext4:/dev/vda,/data:5:10:50:apfs:/dev/disk1";
        let sample = parse_server_stats(raw, Some(&mut prev));
        assert_eq!(sample.cpu_per_core, vec![0., 75.]);
        assert_eq!(sample.mem_used_bytes, 9000 * 1024);
        assert_eq!(sample.mem_cached_bytes, 4000 * 1024);
        assert_eq!(sample.swap_used_bytes, 768 * 1024);
        assert_eq!(sample.top_processes[0], (4.6, "/bin/test".into()));
        assert_eq!(sample.disks[1].capacity_key.as_deref(), Some("apfs:/dev/disk1"));
        let mac = parse_server_stats("CPU_PCT 42 8\nMEM_MB 16000 1000 0 4000 512 128", None);
        assert_eq!(mac.cpu_percent, 42.);
        assert!(mac.cpu_instant);
        assert_eq!(mac.mem_used_bytes, 11000 * 1024 * 1024);
    }
}
