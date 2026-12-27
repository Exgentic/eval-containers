// agentns runs the agent in a network of its own, whose only way out is the
// pod's loopback ports it is given (benchmarks/RULES.md 9, 24d).
//
//	agentns -p PORT [-p PORT]... -u USER -- CMD...   run CMD as USER in the jail
//	agentns reap -u UID                              kill every process of UID's
//
// Root starts a helper as the user, and the helper clones the jail: a new user
// and network namespace that maps only the user's own uid and gid. The user
// owns it, so what the agent creates inside (inotify watches, namespaces) is
// charged to the user's kernel quotas as before, not to root's on the node.
// The jail brings loopback up, gives the pod's own IPv4 addresses to it too (a
// program that binds or dials its hostname still works), listens on each port,
// hands the listeners to root, checks that nothing beyond loopback answers,
// drops every capability set and sets no_new_privs, and execs CMD with only
// the caller's PATH (the caller sets the rest, as run-agent's env -i does). Root
// bridges each connection to the same port on the pod's 127.0.0.1 and forwards
// TERM, INT and HUP. When CMD exits, root kills every process of the user's, so
// nothing the agent started runs on into grading. The exit status is CMD's,
// 128+N when a signal ended it; 77 when the platform refuses the namespace (a
// seccomp profile or LSM, a kernel without it, a node that allows none), where
// the caller may run the agent without it; 70 for any other failure of agentns's.
package main

import (
	"errors"
	"fmt"
	"io"
	"net"
	"os"
	"os/exec"
	"os/signal"
	"os/user"
	"path/filepath"
	"runtime"
	"strconv"
	"strings"
	"syscall"
	"time"
	"unsafe"
)

func die(f string, a ...any) {
	fmt.Fprintf(os.Stderr, "agentns: "+f+"\n", a...)
	os.Exit(70)
}

// fail is die, but 77 when err is the platform refusing the namespace rather
// than a failure. A full namespace quota is ENOSPC too, and another pod's agent
// of the same uid can fill it, so ENOSPC is a refusal only where none is allowed.
func fail(err error, f string, a ...any) {
	refused := errors.Is(err, syscall.EPERM) || errors.Is(err, syscall.EACCES) ||
		errors.Is(err, syscall.ENOSYS) || errors.Is(err, syscall.EINVAL)
	if errors.Is(err, syscall.ENOSPC) {
		for _, k := range []string{"user", "net"} {
			b, _ := os.ReadFile("/proc/sys/user/max_" + k + "_namespaces")
			refused = refused || strings.TrimSpace(string(b)) == "0"
		}
	}
	fmt.Fprintf(os.Stderr, "agentns: "+f+"\n", a...)
	if refused {
		os.Exit(77)
	}
	os.Exit(70)
}

func main() {
	if len(os.Args) > 1 {
		switch os.Args[1] {
		case "__spawn":
			spawn(os.Args[2:])
		case "__init":
			initJail(os.Args[2:])
		case "__kill":
			kill(os.Args[2:])
			return
		}
	}
	reaping := len(os.Args) > 1 && os.Args[1] == "reap"
	args := os.Args[1:]
	if reaping {
		args = args[1:]
	}
	var ports []string
	name := ""
	for len(args) > 1 && (args[0] == "-p" || args[0] == "-u") {
		if args[0] == "-p" {
			n, err := strconv.Atoi(args[1])
			if err != nil || n < 1 || n > 65535 {
				die("bad port %q", args[1])
			}
			if p := strconv.Itoa(n); !contains(ports, p) { // the base URLs often share one
				ports = append(ports, p)
			}
		} else {
			name = args[1]
		}
		args = args[2:]
	}
	if name == "" {
		die("usage: agentns -p PORT... -u USER -- CMD... | agentns reap -u UID")
	}
	if reaping {
		// A uid, resolved before the agent ran: the agent may write the
		// passwd file a name would be looked up in.
		reap(id(name))
		return
	}
	u, err := user.Lookup(name)
	if err != nil {
		die("%v", err)
	}
	uid, gid := id(u.Uid), id(u.Gid)
	if uid == 0 {
		die("the user must not be root")
	}
	if len(args) < 2 || args[0] != "--" {
		die("usage: agentns -p PORT... -u USER -- CMD...")
	}
	groups := []uint32{gid}
	if gs, err := u.GroupIds(); err == nil {
		for _, g := range gs {
			if n := id(g); n != gid {
				groups = append(groups, n)
			}
		}
	}
	pair, err := syscall.Socketpair(syscall.AF_UNIX, syscall.SOCK_SEQPACKET|syscall.SOCK_CLOEXEC, 0)
	if err != nil {
		die("socketpair: %v", err)
	}
	child := os.NewFile(uintptr(pair[1]), "pair")
	spawnArgs := []string{"__spawn", strings.Join(ports, ","), strings.Join(podAddrs(), ",")}
	cmd := exec.Command("/proc/self/exe", append(spawnArgs, args[1:]...)...)
	cmd.Stdin, cmd.Stdout, cmd.Stderr = os.Stdin, os.Stdout, os.Stderr
	// Root's environment stays with root: the helper runs as the user on the
	// pod's network for the whole run.
	cmd.Env = []string{"PATH=" + os.Getenv("PATH")}
	cmd.ExtraFiles = []*os.File{child}
	cmd.SysProcAttr = &syscall.SysProcAttr{
		Credential: &syscall.Credential{Uid: uid, Gid: gid, Groups: groups},
		Pdeathsig:  syscall.SIGKILL,
	}
	if err := cmd.Start(); err != nil {
		die("cannot start the jail's helper: %v", err)
	}
	child.Close()
	for {
		buf, oob := make([]byte, 16), make([]byte, syscall.CmsgSpace(4))
		n, oobn, _, _, err := syscall.Recvmsg(pair[0], buf, oob, 0)
		if err != nil || n == 0 {
			err := cmd.Wait()
			reap(uid)
			if ee, ok := err.(*exec.ExitError); ok && (ee.ExitCode() == 70 || ee.ExitCode() == 77) {
				os.Exit(ee.ExitCode()) // the helper or the jail said why
			}
			die("the jail failed before handing over its listeners")
		}
		if string(buf[:n]) == "." {
			break
		}
		msgs, err := syscall.ParseSocketControlMessage(oob[:oobn])
		if err != nil || len(msgs) != 1 {
			die("listener for port %s: no descriptor", buf[:n])
		}
		fds, err := syscall.ParseUnixRights(&msgs[0])
		if err != nil || len(fds) != 1 {
			die("listener for port %s: no descriptor", buf[:n])
		}
		ln, err := net.FileListener(os.NewFile(uintptr(fds[0]), "ln"))
		if err != nil {
			die("listener: %v", err)
		}
		go bridge(ln, string(buf[:n]))
	}
	syscall.Close(pair[0])
	forward(cmd.Process)
	err = cmd.Wait()
	reap(uid)
	os.Exit(status(err))
}

// spawn runs as the user, in the pod's network: it clones the jail, so the
// user owns it, and passes on the jail's exit status and the signals root
// forwards. It reads nothing the agent can write.
func spawn(a []string) {
	if len(a) < 3 {
		die("__spawn: too few arguments")
	}
	uid, gid := os.Getuid(), os.Getgid()
	cmd := exec.Command("/proc/self/exe", append([]string{"__init"}, a...)...)
	cmd.Stdin, cmd.Stdout, cmd.Stderr = os.Stdin, os.Stdout, os.Stderr
	cmd.ExtraFiles = []*os.File{os.NewFile(3, "pair")}
	cmd.SysProcAttr = &syscall.SysProcAttr{
		Cloneflags:  syscall.CLONE_NEWUSER | syscall.CLONE_NEWNET,
		UidMappings: []syscall.SysProcIDMap{{ContainerID: uid, HostID: uid, Size: 1}},
		GidMappings: []syscall.SysProcIDMap{{ContainerID: gid, HostID: gid, Size: 1}},
		// Kept across the exec into __init only; it empties every set before CMD.
		AmbientCaps: []uintptr{8 /*SETPCAP*/, 10 /*NET_BIND_SERVICE*/, 12 /*NET_ADMIN*/},
		Pdeathsig:   syscall.SIGKILL,
	}
	if err := cmd.Start(); err != nil {
		fail(err, "cannot create the agent's network namespace: %v", err)
	}
	syscall.Close(3)
	forward(cmd.Process)
	os.Exit(status(cmd.Wait()))
}

func forward(p *os.Process) {
	sigs := make(chan os.Signal, 4)
	signal.Notify(sigs, syscall.SIGTERM, syscall.SIGINT, syscall.SIGHUP)
	go func() {
		for s := range sigs {
			p.Signal(s)
		}
	}()
}

// status is the exit status of a child that ended with err: its own, or
// 128+N for signal N.
func status(err error) int {
	if ee, ok := err.(*exec.ExitError); ok {
		if ws, ok := ee.Sys().(syscall.WaitStatus); ok && ws.Signaled() {
			return 128 + int(ws.Signal())
		}
		return ee.ExitCode()
	}
	if err != nil {
		die("%v", err)
	}
	return 0
}

// podAddrs are the pod's own IPv4 addresses, for the jail's loopback.
func podAddrs() []string {
	var out []string
	addrs, _ := net.InterfaceAddrs()
	for _, a := range addrs {
		if n, ok := a.(*net.IPNet); ok && n.IP.To4() != nil && !n.IP.IsLoopback() {
			out = append(out, n.IP.String())
		}
	}
	return out
}

// reap kills every process of the user's, wherever it runs: the jail's, any
// namespace the agent nested in it, and anything it left on the pod's network.
func reap(uid uint32) {
	cmd := exec.Command("/proc/self/exe", "__kill", strconv.FormatUint(uint64(uid), 10))
	cmd.Stderr = os.Stderr
	if err := cmd.Run(); err != nil {
		die("reap: %v", err)
	}
}

// kill starts as root, so none of the user's processes can signal it. One
// process may signal another when the sender's real or effective uid is the
// target's real or saved one, so with the user's uid as its effective uid
// alone, and as its real and saved one a uid no process in the pod holds, it
// reaches the user's processes and nothing else, and they still cannot reach
// it. Then one kill(-1): the kernel signals every process it may signal under
// one lock, and a fork it interrupts fails, so a process that keeps forking
// cannot slip past.
func kill(a []string) {
	if len(a) != 1 || id(a[0]) == 0 {
		die("__kill: bad uid %q", a)
	}
	uid := int(id(a[0]))
	held := map[int]bool{0: true, uid: true}
	ps, _ := filepath.Glob("/proc/[0-9]*/status")
	for _, p := range ps {
		b, _ := os.ReadFile(p)
		for _, l := range strings.Split(string(b), "\n") {
			if f := strings.Fields(l); len(f) == 5 && f[0] == "Uid:" {
				for _, s := range f[1:] {
					n, _ := strconv.Atoi(s)
					held[n] = true
				}
			}
		}
	}
	x := 65533 // below nobody's
	for held[x] {
		x--
	}
	if x <= 0 {
		die("__kill: no uid free")
	}
	if err := syscall.Setresuid(x, uid, x); err != nil {
		die("__kill: setresuid: %v", err)
	}
	if syscall.Getuid() != x || syscall.Geteuid() != uid {
		die("__kill: not uid %d as %d", x, uid)
	}
	if err := syscall.Kill(-1, syscall.SIGKILL); err != nil && err != syscall.ESRCH {
		die("__kill: %v", err)
	}
}

func bridge(ln net.Listener, port string) {
	for {
		c, err := ln.Accept()
		if errors.Is(err, net.ErrClosed) {
			return
		}
		if err != nil { // out of descriptors, say: the next connection may fare better
			time.Sleep(100 * time.Millisecond)
			continue
		}
		go func() {
			defer c.Close()
			u, err := net.Dial("tcp", "127.0.0.1:"+port) // in the pod's namespace
			if err != nil {
				return
			}
			defer u.Close()
			// A plain copy: between two TCP sockets io.Copy splices through a
			// pipe per direction, sized 1 MiB, and pipes count against root's
			// quota, which every container on the node shares.
			done := make(chan struct{})
			go func() {
				io.Copy(struct{ io.Writer }{u}, struct{ io.Reader }{c})
				u.(*net.TCPConn).CloseWrite()
				close(done)
			}()
			io.Copy(struct{ io.Writer }{c}, struct{ io.Reader }{u})
			c.(*net.TCPConn).CloseWrite()
			<-done
		}()
	}
}

// ifreq is struct ifreq: a 16-byte name, then a sockaddr or the flags.
type ifreq [40]byte

func ioctl(fd int, req uintptr, r *ifreq) error {
	if _, _, e := syscall.Syscall(syscall.SYS_IOCTL, uintptr(fd), req, uintptr(unsafe.Pointer(&r[0]))); e != 0 {
		return e
	}
	return nil
}

// loopback brings lo up and gives it each address, as a /32 alias.
func loopback(addrs []string) error {
	fd, err := syscall.Socket(syscall.AF_INET, syscall.SOCK_DGRAM|syscall.SOCK_CLOEXEC, 0)
	if err != nil {
		return err
	}
	defer syscall.Close(fd)
	var r ifreq
	copy(r[:], "lo")
	if err := ioctl(fd, syscall.SIOCGIFFLAGS, &r); err != nil {
		return err
	}
	*(*uint16)(unsafe.Pointer(&r[16])) |= syscall.IFF_UP
	if err := ioctl(fd, syscall.SIOCSIFFLAGS, &r); err != nil {
		return err
	}
	for i, a := range addrs {
		ip := net.ParseIP(a).To4()
		if ip == nil {
			return fmt.Errorf("not an IPv4 address: %q", a)
		}
		r = ifreq{}
		copy(r[:15], fmt.Sprintf("lo:%d", i))
		*(*uint16)(unsafe.Pointer(&r[16])) = syscall.AF_INET
		copy(r[20:24], ip)
		if err := ioctl(fd, syscall.SIOCSIFADDR, &r); err != nil {
			return fmt.Errorf("%s: %v", a, err)
		}
		copy(r[20:24], []byte{255, 255, 255, 255})
		if err := ioctl(fd, syscall.SIOCSIFNETMASK, &r); err != nil {
			return fmt.Errorf("%s: %v", a, err)
		}
	}
	return nil
}

func send(msg string, fd int) {
	var oob []byte
	if fd >= 0 {
		oob = syscall.UnixRights(fd)
	}
	if err := syscall.Sendmsg(3, []byte(msg), oob, nil, 0); err != nil {
		die("sendmsg: %v", err)
	}
}

// initJail runs inside the new namespaces, as the user, before CMD.
func initJail(a []string) {
	// Capabilities and no_new_privs belong to a thread: drop them on the one
	// that execs CMD.
	runtime.LockOSThread()
	if len(a) < 3 {
		die("__init: too few arguments")
	}
	var ports, addrs []string
	if a[0] != "" {
		ports = strings.Split(a[0], ",")
	}
	if a[1] != "" {
		addrs = strings.Split(a[1], ",")
	}
	argv := a[2:]
	if err := loopback(addrs); err != nil {
		fail(err, "loopback: %v", err) // an LSM that leaves the namespace no capability
	}
	// Every local address: 127.0.0.1, ::1 where the kernel has IPv6, and the
	// pod's own addresses just given to lo.
	for _, p := range ports {
		ln, err := net.Listen("tcp", ":"+p)
		if err != nil {
			die("listen :%s: %v", p, err)
		}
		f, _ := ln.(*net.TCPListener).File()
		send(p, int(f.Fd()))
		f.Close()
		ln.Close()
	}
	send(".", -1)
	syscall.Close(3)
	// Fail closed: only loopback is up (a new namespace also gets the kernel's
	// fallback tunnels, tunl0 and the like, down and with no address, and the
	// agent will hold no capability to raise them), and nothing off the pod answers.
	ifs, err := net.Interfaces()
	if err != nil {
		die("self-check: %v", err)
	}
	for _, i := range ifs {
		if i.Name != "lo" && i.Flags&net.FlagUp != 0 {
			die("self-check: interface %s is up, want only lo", i.Name)
		}
	}
	probes := []string{"tcp 1.1.1.1:443", "tcp [2606:4700:4700::1111]:443", "udp 8.8.8.8:53"}
	if b, err := os.ReadFile("/etc/resolv.conf"); err == nil {
		for _, l := range strings.Split(string(b), "\n") {
			// One on loopback or the pod's own address is the jail's own, not a way out.
			if f := strings.Fields(l); len(f) == 2 && f[0] == "nameserver" {
				if ip := net.ParseIP(f[1]); ip != nil && !ip.IsLoopback() && !contains(addrs, ip.String()) {
					probes = append(probes, "udp "+net.JoinHostPort(f[1], "53"), "tcp "+net.JoinHostPort(f[1], "53"))
				}
			}
		}
	}
	if h := os.Getenv("KUBERNETES_SERVICE_HOST"); h != "" {
		probes = append(probes, "tcp "+net.JoinHostPort(h, os.Getenv("KUBERNETES_SERVICE_PORT")))
	}
	for _, p := range probes {
		f := strings.Fields(p)
		// A UDP dial fails only without a route; a TCP one also when nothing answers.
		if c, err := net.DialTimeout(f[0], f[1], time.Second); err == nil {
			c.Close()
			die("self-check: %s is reachable from the jail", p)
		}
	}
	// Nothing left: every capability set empty, no new privileges, no
	// descriptor but stdio.
	for c := 0; c < 64; c++ {
		syscall.RawSyscall(syscall.SYS_PRCTL, 24 /*PR_CAPBSET_DROP*/, uintptr(c), 0)
	}
	syscall.RawSyscall6(syscall.SYS_PRCTL, 47 /*PR_CAP_AMBIENT*/, 4 /*CLEAR_ALL*/, 0, 0, 0, 0)
	hdr := struct{ version, pid uint32 }{0x20080522, 0}
	var data [2]struct{ effective, permitted, inheritable uint32 }
	if _, _, e := syscall.RawSyscall(syscall.SYS_CAPSET, uintptr(unsafe.Pointer(&hdr)), uintptr(unsafe.Pointer(&data[0])), 0); e != 0 {
		die("capset: %v", e)
	}
	if _, _, e := syscall.RawSyscall6(syscall.SYS_PRCTL, 38 /*PR_SET_NO_NEW_PRIVS*/, 1, 0, 0, 0, 0); e != 0 {
		die("no_new_privs: %v", e)
	}
	// Every descriptor of ours is close-on-exec already; this is for one
	// inherited without it (close_range would do, but not before Linux 5.11).
	if ents, err := os.ReadDir("/proc/self/fd"); err == nil {
		for _, e := range ents {
			if fd, err := strconv.Atoi(e.Name()); err == nil && fd > 2 {
				syscall.CloseOnExec(fd)
			}
		}
	} else {
		die("descriptors: %v", err)
	}
	path, err := exec.LookPath(argv[0])
	if err != nil {
		die("%v", err)
	}
	die("exec: %v", syscall.Exec(path, argv, os.Environ()))
}

// id is a uid or gid as the kernel takes it: 32 bits, and not -1, which
// set*id reads as "unchanged". Any other value would wrap, 2^32 to root.
func id(s string) uint32 {
	n, err := strconv.ParseUint(s, 10, 32)
	if err != nil || n == 0xFFFFFFFF {
		die("bad id %q", s)
	}
	return uint32(n)
}

func contains(s []string, x string) bool {
	for _, y := range s {
		if y == x {
			return true
		}
	}
	return false
}
