// Each engine runs inside its own Apple Container VM without mounts or external
// networking. Never use a host engine context, socket or caller-provided ID.
import assert from 'node:assert/strict';
import { execFileSync } from 'node:child_process';
import { randomUUID } from 'node:crypto';
import { readFileSync, statSync } from 'node:fs';
import { setTimeout as sleep } from 'node:timers/promises';

export async function startWorker(engine) {
  assert(['docker', 'podman'].includes(engine));
  const podman = engine === 'podman';
  const rootless = process.env.NETCATTY_MONITOR_ROOTLESS === '1';
  assert(!rootless || podman, 'Rootless fixture requires Podman');
  const dual = process.env.NETCATTY_MONITOR_DUAL_CPU === '1';
  const cores = dual ? '2' : '1';
  const name = 'nc-worker-' + randomUUID();
  const image = podman ? 'docker.io/library/alpine:latest' : 'docker.io/library/docker:27.5.1-dind';
  const cli = (...args) => execFileSync('container', args,
    { encoding: 'utf8', timeout: 15000, stdio: ['ignore', 'pipe', 'pipe'] });
  const guest = (...args) => cli('exec', name, ...args);
  const user = (...args) => rootless
    ? guest('sh', '-ec', `
        echo $$ >/sys/fs/cgroup/monitor/session/cgroup.procs
        export XDG_RUNTIME_DIR=/run/user/1000
        exec su -s /bin/sh -c 'exec "$@"' -- monitor session "$@"
      `, 'login', ...args)
    : guest(...args);
  const run = (...args) => user(engine, ...args);
  const [meta] = JSON.parse(cli('image', 'inspect', image));
  assert.equal(meta.configuration.descriptor.digest, podman ?
    'sha256:69447917796609cfd4bc55d0e4989e311549510ca3c5ee4eb768e25dce5f78bc' :
    'sha256:aa3df78ecf320f5fafdce71c659f1629e96e9de0968305fe1de670e0ca9176ce');
  // Inside the offline VM, leave the parent cgroup empty so it can
  // delegate resource accounting to the nested worker.
  const init = `cd /sys/fs/cgroup
mkdir supervisor
echo $$ >supervisor/cgroup.procs
echo '+memory +cpu' >cgroup.subtree_control
cd /
exec "$@"`;
  cli('run', '--network', 'none', '--name', name, '--cpus', cores, '-m', '768M',
    '--cap-add', 'SYS_ADMIN', '--cap-add', 'NET_ADMIN', '-d',
    '--entrypoint', '/bin/sh', image, '-ec', init, 'supervisor',
    ...(podman ? ['sleep', '1200'] : [
      '/usr/local/bin/dockerd',
      '--host=unix:///var/run/docker.sock', '--bridge=none', '--iptables=false',
      '--ip6tables=false', '--ip-forward=false', '--ip-masq=false', '--storage-driver=vfs']));
  function close() {
    // Some Apple Container versions report an error removing Docker's
    // empty cgroup on the first stop, after dockerd already exited.
    try { cli('stop', name); } catch { cli('stop', name); }
    cli('delete', name);
    process.off('exit', close);
  }
  process.once('exit', close);
  try {
    if (podman) {
      const repo = process.env.NETCATTY_MONITOR_APK_REPO;
      assert(repo?.startsWith('/'), 'Need an absolute Alpine repository path');
      for (const section of ['main', 'community']) {
        const path = repo + '/' + section;
        assert(statSync(path + '/aarch64/APKINDEX.tar.gz').isFile());
        cli('cp', path, name + ':/tmp/');
      }
      guest('apk', 'add', '--no-network', '--repositories-file', '/dev/null',
        '-X', '/tmp/main', '-X', '/tmp/community', 'podman=6.2.1-r0');
      guest('sh', '-ec', `printf '[engine]\ncgroup_manager="cgroupfs"\nevents_logger="file"\n[containers]\nlog_driver="k8s-file"\npids_limit=0\n' >/etc/containers/containers.conf
printf '[storage]\ndriver="vfs"\n' >/etc/containers/storage.conf`);
      if (rootless) {
        guest('sh', '-ec', `
          adduser -D -u 1000 monitor
          mkdir -p /run/user/1000 /sys/fs/cgroup/monitor
          chmod 700 /run/user/1000
          cd /sys/fs/cgroup/monitor
          mkdir session
          chown 1000:1000 /run/user/1000 . cgroup.procs cgroup.threads cgroup.subtree_control
          echo 'monitor:100000:65536' >/etc/subuid
          echo 'monitor:100000:65536' >/etc/subgid
          echo '+cpu +memory' >/sys/fs/cgroup/monitor/cgroup.subtree_control
        `);
        const identity = user('sh', '-ec', 'id -u; grep CapEff /proc/self/status; cat /proc/self/cgroup');
        assert.match(identity, /^1000\nCapEff:\s+0+\n0::\/monitor\/session\n$/);
        assert.equal(run('info', '--format', '{{.Host.Security.Rootless}}').trim(), 'true');
        console.log('Rootless Podman', identity.trim());
      }
      assert.match(run('--version'), /podman version 6\.2\.1/);
    } else {
      for (let i = 0; i < 100; i++) {
        if (guest('sh', '-c', 'if test -S /var/run/docker.sock; then echo ready; fi').trim()) break;
        await sleep(100);
      }
      assert.equal(run('version', '--format', '{{.Server.Version}}').trim(), '27.5.1');
    }
    // Apple Container exposes extra online CPUs for guest services.
    // The parent quota limits the actual workload, not /proc/cpuinfo.
    const online = Number(guest('grep', '-c', '^processor', '/proc/cpuinfo').trim());
    const [quota, period] = guest('cat', '/sys/fs/cgroup/cpu.max').trim().split(/\s+/).map(Number);
    assert.equal(quota / period, Number(cores));
    assert(online >= Number(cores));
    console.log('Guest CPU quota', quota / period, 'online', online);
    const script = readFileSync(new URL('./container-worker.sh', import.meta.url), 'utf8');
    // A separate root-owned namesake must never be listed or controlled
    // through the monitor user's Podman store.
    let admin;
    if (rootless) {
      admin = guest('sh', '-ec', `
        cd /
        tar -chf - bin/busybox lib/ld-musl-aarch64.so.1 | podman import - localhost/control:local >/dev/null
        podman run -d --name queue-worker --network none localhost/control:local /bin/busybox sleep 300
      `).trim();
      assert.match(admin, /^[0-9a-f]{64}$/);
      assert.equal(run('ps', '-aq').trim(), '');
    }
    const adminState = () => guest('podman', 'inspect', '--format', '{{.State.Pid}} {{.State.StartedAt}}', admin).trim();
    const untouched = rootless && adminState();
    if (rootless) assert.match(untouched, /^[1-9]\d* /);
    const full = user('sh', '-ec', script, 'worker', engine, cores, rootless ? 'user' : 'root').trim().split('\n').at(-1);
    assert.match(full, /^[0-9a-f]{64}$/);
    const id = full.slice(0, 12);
    const inspect = () => JSON.parse(run('inspect', '--format', '{{json .State}}', full));
    let state = inspect();
    assert(state.Running && state.Pid > 0);
    console.log('Private guest', engine, name, 'initial', id, state.Pid, state.StartedAt);
    const group = rootless ? '/monitor/libpod-' + full : (podman ? '/libpod_parent/libpod-' : '/docker/') + full;
    const sample = () => {
      const dir = '/sys/fs/cgroup' + group;
      const pid = String(state.Pid);
      const output = guest('sh', '-ec', `
        cd "$1"
        cat memory.current memory.max
        awk '/^cpu / {print $2+$3+$4+$5+$6+$7+$8+$9}' /proc/stat
        awk '/^usage_usec / {print $2}' cpu.stat
        awk '{print $1}' /proc/uptime
        awk '{print $22}' "/proc/$2/stat"
      `, 'sample', dir, pid);
      const [bytes, limit, ticks, usec, uptime, startTicks] = output.trim().split(/\s+/).map(Number);
      assert.equal(limit, 128 * 1024 * 1024);
      assert(usec > 0);
      return { bytes, limit, ticks, usec, elapsed: uptime - startTicks / 100 };
    };
    const verbs = ['stop', 'start', 'restart'];
    let index = 0;
    let logReads = 0;
    return {
      id, close,
      rows(read) {
        assert.equal(index, Math.min(read - 1, 3));
        const list = run('ps', '-a', '--no-trunc', '--format',
          '{{.ID}}\\t{{.Names}}\\t{{.Image}}\\t{{.State}}\\t{{.Status}}\\t{{.Ports}}').trimEnd();
        assert.equal(list.split('\n').length, 1);
        const tag = podman ? 'localhost/nc-monitor-worker:local' : 'nc-monitor-worker:local';
        assert.deepEqual(list.split('\t').slice(0, 4), [full, 'queue-worker', tag, state.Status]);
        const mib = [8, 0, 16, 24][index];
        let before;
        if (state.Running) {
          const pid = String(state.Pid);
          assert.equal(guest('cat', '/proc/' + pid + '/cgroup').trim(), '0::' + group);
          if (rootless) {
            assert.match(guest('cat', '/proc/' + pid + '/status'), /^Uid:\s+1000\s+1000\s+1000\s+1000$/m);
            const ready = run('exec', full, '/bin/busybox', 'sh', '-ec', `
              for i in $(/bin/busybox seq 1 50); do
                if [ "$(/bin/busybox cat /ready 2>/dev/null)" = "$1" ]; then echo ready; exit 0; fi
                /bin/busybox sleep 0.05
              done
              exit 1
            `, 'ready', String(mib));
            assert.equal(ready.trim(), 'ready');
          } else guest('sh', '-ec', `
            for i in $(seq 1 50); do
              if [ "$(cat "/proc/$1/root/ready" 2>/dev/null)" = "$2" ]; then exit 0; fi
              sleep 0.05
            done
            exit 1
          `, 'ready', pid, String(mib));
          // Let both processes contribute to the first lifetime sample.
          if (dual && podman && read <= 4) guest('sleep', '0.6');
          before = sample();
        }
        const stats = run('stats', '--no-stream', '--no-trunc', '--format',
          '{{.ID}}\\t{{.CPUPerc}}\\t{{.MemUsage}}\\t{{.MemPerc}}\\t{{.NetIO}}\\t{{.BlockIO}}').trimEnd();
        if (before) {
          const after = sample();
          const [, cpu, mem, percent] = stats.split('\t');
          if (dual) assert(parseFloat(cpu) > 100, `two-core workload reported ${cpu}`);
          const pattern = podman ? /^([0-9.]+)MB \/ ([0-9.]+)MB$/ : /^([0-9.]+)MiB \/ ([0-9.]+)MiB$/;
          const match = pattern.exec(mem);
          const scale = podman ? 1e6 : 1048576;
          assert(match, mem);
          const bytes = Number(match[1]) * scale;
          const payload = mib * 1024 * 1024;
          console.log('cgroup', mib, 'MiB', before, after, cpu, mem, percent);
          assert(bytes >= payload && bytes < payload + 4 * 1024 * 1024);
          assert(Math.abs(Number(match[2]) * scale - after.limit) < 50000);
          assert(Math.abs(parseFloat(percent) - bytes / after.limit * 100) < 0.02);
          // The stats process samples between our two counter reads.
          if (podman) {
            // The pinned guest reports process start ticks at 100 Hz.
            // Allow 30 ms for tick rounding and the runtime's start timestamp.
            const usage = parseFloat(cpu);
            const minCpu = before.usec / (after.elapsed + 0.03) / 10000;
            const maxCpu = after.usec / (before.elapsed - 0.03) / 10000;
            assert(before.elapsed > 0.03 && after.elapsed >= before.elapsed);
            assert(usage >= minCpu - 0.01 && usage <= maxCpu + 0.01, `${minCpu} <= ${usage} <= ${maxCpu}`);
          } else {
            const elapsed = after.elapsed - before.elapsed;
            const system = (after.ticks - before.ticks) / (100 * online);
            const average = (after.usec - before.usec) / system / 10000;
            console.log('wall', elapsed, 'system', system);
            // Docker reports interval usage. Our enclosing sample has
            // slightly different boundaries and includes partial work cycles.
            const measured = parseFloat(cpu);
            console.log('docker interval CPU', average, 'displayed', measured);
            assert(average > 0 && measured > 0 && Math.abs(average - measured) <= 5);
          }
          const low = Math.min(before.bytes, after.bytes);
          const high = Math.max(before.bytes, after.bytes);
          assert(bytes >= low - 1048576 && bytes <= high + 1048576);
        }
        if (state.Running) {
          assert.equal(stats.split('\t').length, 6);
          assert.equal(stats.split('\t')[0], full);
          assert.match(stats.split('\t')[2], /^.+ \/ .+$/);
          assert.match(stats.split('\t')[1], /^[0-9.]+%$/);
        } else {
          assert.equal(stats, '');
        }
        console.log(engine, 'read', read, state.Status, stats || '-');
        return [list, `__NC_${engine.toUpperCase()}_STATS__`, stats];
      },
      act(key) {
        const verb = verbs[index];
        assert(verb);
        assert.equal(key, engine + '-' + verb);
        const before = inspect();
        assert.equal(before.StartedAt, state.StartedAt);
        assert.equal(before.Pid, state.Pid);
        const result = user('sh', '-ec', 'exec "$@" 2>&1', 'action', engine, verb, '--', id);
        assert.equal(result.trim().split('\n').at(-1), id);
        state = inspect();
        assert.equal(state.ExitCode, 0);
        if (verb === 'stop') {
          assert.equal(state.Status, 'exited');
          assert.equal(state.Pid, 0);
        } else {
          assert(state.Running && state.Pid > 0);
          assert.notEqual(state.Pid, before.Pid);
          assert.notEqual(state.StartedAt, before.StartedAt);
        }
        if (rootless) assert.equal(adminState(), untouched);
        index++;
        console.log(engine, verb, state.Status, state.Pid, state.StartedAt);
        return result;
      },
      logs() {
        assert.equal(index, 3);
        assert.equal(logReads++, 0);
        const text = run('logs', '--tail', '120', '--timestamps', '--', id);
        const events = text.trimEnd().split('\n').map(line => {
          const [stamp, event] = line.split(' ');
          assert(Number.isFinite(Date.parse(stamp)));
          return event;
        });
        assert.deepEqual(events, ['nc-start-启动', 'nc-stop-停止', 'nc-start-启动', 'nc-stop-停止', 'nc-start-启动']);
        console.log(engine, 'log events', events.join(' '));
        return text;
      },
      verify() {
        assert.equal(index, verbs.length);
        assert.equal(logReads, 1);
        assert.equal(inspect().Pid, state.Pid);
        run('rm', '-f', full);
        if (rootless) {
          assert.equal(adminState(), untouched);
          console.log('Separate root-owned namesake unchanged', admin.slice(0, 12), untouched);
          guest('podman', 'rm', '-f', admin);
        }
        assert.equal(run('ps', '-aq').trim(), '');
      },
    };
  } catch (error) {
    close();
    throw error;
  }
}
