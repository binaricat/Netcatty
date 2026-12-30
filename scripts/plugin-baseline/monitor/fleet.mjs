// Local-only monitor inputs. Never execute the shell commands supplied by a plugin.
export const epoch = Date.parse('2026-12-19T12:00:00Z');

export function createFleet() {
  const hosts = ['api-east', 'queue-west', 'desktop'].map((label, index) => ({
    hostBindingToken: 'hb_' + label,
    metadata: {
      label,
      hostname: '192.0.2.' + (11 + index),
      group: 'Lab',
      protocol: index === 2 ? 'rdp' : 'ssh',
      port: index === 2 ? 3389 : 22,
      os: index === 2 ? 'Windows' : 'Debian',
    },
  }));
  const samples = [0, 0, 0];
  const requests = new Set();
  let requestCount = 0;
  function track(kind) {
    requestCount++;
    requests.add(kind);
  }
  const vault = {
    async selectHosts({ durable }) {
      if (!durable) throw new Error('Missing durable host request');
      return { cancelled: false, hosts: structuredClone(hosts) };
    },
    async resolveHostBindings({ hostBindingTokens }) {
      return {
        hosts: hosts
          .filter((h) => hostBindingTokens.includes(h.hostBindingToken))
          .map((h) => ({ ...structuredClone(h), status: 'available' })),
      };
    },
    async probeHost({ hostBindingToken, protocol, port }) {
      if (hostBindingToken !== hosts[2].hostBindingToken) throw new Error('Unexpected host probe');
      track('rdp');
      samples[2]++;
      return {
        reachable: true,
        protocol,
        port,
        rttMs: 18 + (samples[2] % 6),
        bannerVerified: true,
        bannerDetail: 'RDP-TLS',
        checkedAt: Date.now(),
      };
    },
    async execHostCommand({ hostBindingToken, command }) {
      const index = hosts.slice(0, 2).findIndex((h) => h.hostBindingToken === hostBindingToken);
      if (index < 0) throw new Error('Unexpected host binding');
      const result = (kind, stdout) => {
        track(kind);
        return { stdout, stderr: '', exitCode: 0, latencyMs: 11 + index, responseLatencyMs: 15 + index };
      };
      if (command.includes('OSFAM:linux')) {
        const tick = ++samples[index];
        const idle = 800 + tick * (index ? 90 : 135) + 8 * (tick % 3);
        return result(
          'stats',
          [
            'OSFAM:linux',
            'CPURAW:' + (1500 + tick * 200) + ' ' + idle + ' 4 0',
            'CORES:4',
            'PERCORERAW:250:125,250:125,250:125,250:125',
            'MEMINFO:8388608 2097152 262144 1048576 1048576 1048576 2097152 524288 4194304',
            'NET:eth0:' + tick * 75000 + ':' + tick * 9600,
            'DISKIO:' + (100 + tick * 5) + ';sda:' + tick * 100 + ':' + tick * 20,
            'PARTITIONIO:',
            'DISKMOUNTS:',
            'THERMALS:cpu:48000',
            'HOST:' + hosts[index].metadata.label,
            'OS:Debian 12',
            'KERNEL:6.1.0',
            'UPTIME:' + (5000 + tick * 5),
            'LOAD:0.40 0.35 0.30',
          ].join('|'),
        );
      }
      if (command.includes('DISKS:$disks')) return result('disks', 'DISKS:/:40.0:100.0:40:fs=ext4:/dev/sda1');
      if (command.includes('nvidia-smi'))
        return result(
          'gpu',
          index ? '' : 'GPU:62 4096 16384 NVIDIA L4 ;; 0\tNVIDIA L4\t62\t4096\t16384\t54\t70.0',
        );
      if (command.includes('__NC_SYSTEMD__'))
        return result(
          'services',
          [
            '__NC_SYSTEMD__',
            'sshd.service loaded active running OpenSSH',
            '__NC_DOCKER__',
            'deadbeef1234\tworker\timg:1\trunning\tUp 6 minutes\t',
            '__NC_PODMAN__',
          ].join('\n'),
        );
      if (command.includes('__NC_PORTS__'))
        return result(
          'ports',
          '__NC_PORTS__\ntcp LISTEN 0 128 0.0.0.0:22 0.0.0.0:* users:(("sshd",pid=100,fd=3))\n__NC_SOCKSUMMARY__\nLISTEN:1',
        );
      if (command.includes('ps -axo pid='))
        return result('processes', ' 100 root 5.0 1.2 12000 Ss 10:00 /usr/sbin/sshd -D');
      if (command.includes('__NC_FD__'))
        return result(
          'audit',
          [
            '__NC_FD__',
            '1200:65536',
            '__NC_REBOOT__',
            '0',
            '__NC_WHO__',
            'ops pts/0 2026-12-19 08:00 (192.0.2.200)',
            '__NC_FAILEDAUTH__',
            '0',
          ].join('\n'),
        );
      track('unknown');
      throw new Error('No fixture for requested command');
    },
  };
  return {
    hosts,
    samples,
    requests,
    vault,
    get requestCount() {
      return requestCount;
    },
  };
}
