//! Consultas al núcleo de macOS sin lanzar subprocesos.
//!
//! El panel preguntaba «quién escucha cada puerto» y «desde qué carpeta corre»
//! con `lsof`, un proceso nuevo por consulta. `libproc` —la misma interfaz que
//! usa `lsof` por dentro— lo contesta en el propio proceso. En otros sistemas
//! estas funciones devuelven `None` y `probe` recurre a `lsof`.

/// Un socket TCP en escucha.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Listener {
    pub port: u16,
    pub pid: u32,
    pub command: String,
}

/// Lo imprescindible de un proceso para reconstruir su árbol.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ProcessNode {
    pub pid: u32,
    pub parent: u32,
    pub group: u32,
}

/// Consumo acumulado de un proceso.
#[derive(Debug, Clone, Copy, Default)]
pub struct Usage {
    /// Tiempo de CPU consumido desde que arrancó, en nanosegundos.
    pub cpu_ns: u64,
    /// Memoria física atribuida (la cifra «Memoria» del Monitor de Actividad).
    pub memory_bytes: u64,
}

#[cfg(target_os = "macos")]
mod imp {
    use super::{Listener, ProcessNode, Usage};
    use std::ffi::{c_int, c_void, CStr};
    use std::mem::{size_of, zeroed};
    use std::sync::OnceLock;

    /// `PROC_PIDFDSOCKETINFO` de <sys/proc_info.h>; `libc` no la exporta.
    const PIDFD_SOCKET_INFO: c_int = 3;
    /// `sizeof(struct socket_fdinfo)`.
    const SOCKET_FDINFO_SIZE: usize = 792;
    // Desplazamientos dentro de `socket_fdinfo`: 24 bytes de `proc_fileinfo` y
    // luego `socket_info`, cuya unión por protocolo empieza en el byte 240.
    const KIND_OFFSET: usize = 24 + 232;
    const LOCAL_PORT_OFFSET: usize = 24 + 240 + 4;
    const TCP_STATE_OFFSET: usize = 24 + 240 + 80;
    /// `insi_vflag`: 1 si el socket atiende IPv4, 2 si atiende IPv6.
    const IP_VERSION_OFFSET: usize = 24 + 240 + 24;
    const SOCKINFO_TCP: i32 = 2;
    const TCP_LISTEN: i32 = 1;

    pub fn all_pids() -> Vec<u32> {
        // Margen para los procesos que nazcan entre las dos llamadas.
        let expected = unsafe { libc::proc_listallpids(std::ptr::null_mut(), 0) }.max(0) as usize + 64;
        let mut pids = vec![0i32; expected];
        let count = unsafe {
            libc::proc_listallpids(pids.as_mut_ptr().cast::<c_void>(), (pids.len() * size_of::<i32>()) as c_int)
        }
        .max(0) as usize;
        pids.truncate(count);
        pids.into_iter().filter(|pid| *pid > 0).map(|pid| pid as u32).collect()
    }

    fn pid_info<T>(pid: u32, flavor: c_int) -> Option<T> {
        let size = size_of::<T>() as c_int;
        // SAFETY: las estructuras que se piden son C planas, válidas a ceros, y
        // solo se devuelven si el núcleo las rellenó enteras.
        unsafe {
            let mut info: T = zeroed();
            let written = libc::proc_pidinfo(pid as c_int, flavor, 0, (&mut info as *mut T).cast::<c_void>(), size);
            (written == size).then_some(info)
        }
    }

    pub fn command_name(pid: u32) -> String {
        let mut buffer = [0u8; 256];
        let written = unsafe { libc::proc_name(pid as c_int, buffer.as_mut_ptr().cast::<c_void>(), buffer.len() as u32) };
        String::from_utf8_lossy(&buffer[..written.max(0) as usize]).into_owned()
    }

    fn read_i32(buffer: &[u8], offset: usize) -> i32 {
        i32::from_ne_bytes([buffer[offset], buffer[offset + 1], buffer[offset + 2], buffer[offset + 3]])
    }

    /// Puertos TCP en escucha de un proceso. `descriptors` se reutiliza entre
    /// llamadas para no reservar memoria por proceso.
    fn listening_ports_of(pid: u32, descriptors: &mut Vec<libc::proc_fdinfo>, ports: &mut Vec<(u16, u8)>) {
        ports.clear();
        let entry = size_of::<libc::proc_fdinfo>();
        let needed = unsafe { libc::proc_pidinfo(pid as c_int, libc::PROC_PIDLISTFDS, 0, std::ptr::null_mut(), 0) };
        // Cero o negativo: el proceso terminó o es de otro usuario.
        if needed <= 0 {
            return;
        }
        let capacity = needed as usize / entry + 16;
        descriptors.clear();
        descriptors.resize(capacity, libc::proc_fdinfo { proc_fd: 0, proc_fdtype: 0 });
        let written = unsafe {
            libc::proc_pidinfo(
                pid as c_int,
                libc::PROC_PIDLISTFDS,
                0,
                descriptors.as_mut_ptr().cast::<c_void>(),
                (capacity * entry) as c_int,
            )
        };
        let count = (written.max(0) as usize / entry).min(capacity);
        let mut info = [0u8; SOCKET_FDINFO_SIZE];
        for descriptor in &descriptors[..count] {
            if descriptor.proc_fdtype != libc::PROX_FDTYPE_SOCKET as u32 {
                continue;
            }
            let written = unsafe {
                libc::proc_pidfdinfo(
                    pid as c_int,
                    descriptor.proc_fd,
                    PIDFD_SOCKET_INFO,
                    info.as_mut_ptr().cast::<c_void>(),
                    SOCKET_FDINFO_SIZE as c_int,
                )
            };
            if written as usize != SOCKET_FDINFO_SIZE
                || read_i32(&info, KIND_OFFSET) != SOCKINFO_TCP
                || read_i32(&info, TCP_STATE_OFFSET) != TCP_LISTEN
            {
                continue;
            }
            // El puerto viaja en orden de red dentro de un entero de 32 bits.
            let port = u16::from_be(read_i32(&info, LOCAL_PORT_OFFSET) as u16);
            let version = info[IP_VERSION_OFFSET];
            if port == 0 {
                continue;
            }
            match ports.iter_mut().find(|(known, _)| *known == port) {
                Some((_, versions)) => *versions |= version,
                None => ports.push((port, version)),
            }
        }
    }

    pub fn listeners() -> Option<Vec<Listener>> {
        let mut found = Vec::new();
        let mut descriptors = Vec::new();
        let mut ports = Vec::new();
        for pid in all_pids() {
            listening_ports_of(pid, &mut descriptors, &mut ports);
            if ports.is_empty() {
                continue;
            }
            let command = command_name(pid);
            found.extend(ports.iter().map(|&(port, _)| Listener { port, pid, command: command.clone() }));
        }
        Some(found)
    }

    /// ¿El proceso escucha ese puerto solo por IPv6? Es lo que hacen Vite y Astro
    /// con `localhost`, y permite que otro servidor ocupe el mismo número en IPv4.
    pub fn listens_only_on_ipv6(pid: u32, port: u16) -> bool {
        let mut ports = Vec::new();
        listening_ports_of(pid, &mut Vec::new(), &mut ports);
        ports.iter().any(|&(found, versions)| found == port && versions & 3 == 2)
    }

    /// Directorio de trabajo de un proceso.
    pub fn cwd(pid: u32) -> Option<String> {
        let info: libc::proc_vnodepathinfo = pid_info(pid, libc::PROC_PIDVNODEPATHINFO)?;
        // SAFETY: el núcleo escribe una ruta terminada en cero en `vip_path`.
        let path = unsafe { CStr::from_ptr(info.pvi_cdir.vip_path.as_ptr().cast()) };
        let path = path.to_string_lossy();
        (!path.is_empty()).then(|| path.into_owned())
    }

    /// Segundos Unix en los que arrancó el proceso.
    pub fn started_at(pid: u32) -> Option<i64> {
        let info: libc::proc_bsdinfo = pid_info(pid, libc::PROC_PIDTBSDINFO)?;
        i64::try_from(info.pbi_start_tvsec).ok()
    }

    pub fn process_table() -> Vec<ProcessNode> {
        all_pids()
            .into_iter()
            .filter_map(|pid| {
                let info: libc::proc_bsdinfo = pid_info(pid, libc::PROC_PIDTBSDINFO)?;
                Some(ProcessNode { pid, parent: info.pbi_ppid, group: info.pbi_pgid })
            })
            .collect()
    }

    /// Los tiempos de CPU llegan en «ticks» de Mach: en Apple Silicon uno son
    /// 125/3 ns, así que leerlos como nanosegundos daba cifras 42 veces menores.
    fn timebase() -> (u64, u64) {
        static TIMEBASE: OnceLock<(u64, u64)> = OnceLock::new();
        *TIMEBASE.get_or_init(|| {
            #[repr(C)]
            struct Timebase {
                numer: u32,
                denom: u32,
            }
            extern "C" {
                fn mach_timebase_info(info: *mut Timebase) -> c_int;
            }
            let mut info = Timebase { numer: 1, denom: 1 };
            let status = unsafe { mach_timebase_info(&mut info) };
            if status == 0 && info.denom != 0 { (info.numer.into(), info.denom.into()) } else { (1, 1) }
        })
    }

    pub fn usage(pid: u32) -> Option<Usage> {
        // SAFETY: `rusage_info_v2` es C plana y se descarta si la llamada falla.
        let info = unsafe {
            let mut info: libc::rusage_info_v2 = zeroed();
            let pointer = (&mut info as *mut libc::rusage_info_v2).cast::<libc::rusage_info_t>();
            if libc::proc_pid_rusage(pid as c_int, libc::RUSAGE_INFO_V2, pointer) != 0 {
                return None;
            }
            info
        };
        let (numer, denom) = timebase();
        let ticks = info.ri_user_time.saturating_add(info.ri_system_time);
        Some(Usage {
            cpu_ns: (u128::from(ticks) * u128::from(numer) / u128::from(denom)) as u64,
            memory_bytes: info.ri_phys_footprint,
        })
    }
}

#[cfg(not(target_os = "macos"))]
mod imp {
    use super::{Listener, ProcessNode, Usage};

    pub fn listeners() -> Option<Vec<Listener>> { None }
    pub fn command_name(_pid: u32) -> String { String::new() }
    pub fn listens_only_on_ipv6(_pid: u32, _port: u16) -> bool { false }
    pub fn cwd(_pid: u32) -> Option<String> { None }
    pub fn started_at(_pid: u32) -> Option<i64> { None }
    pub fn process_table() -> Vec<ProcessNode> { Vec::new() }
    pub fn usage(_pid: u32) -> Option<Usage> { None }
}

pub use imp::{command_name, cwd, listeners, listens_only_on_ipv6, process_table, started_at, usage};

/// `root`, sus descendientes y los miembros del grupo que lidera. Un
/// `npm run dev` reparte el trabajo entre nietos: medir solo al hijo directo
/// daría siempre un consumo ridículo.
pub fn process_tree(root: u32, table: &[ProcessNode]) -> Vec<u32> {
    let mut members = vec![root];
    let mut index = 0;
    while index < members.len() {
        let current = members[index];
        for node in table {
            if (node.parent == current || (node.group == root && node.pid != root)) && !members.contains(&node.pid) {
                members.push(node.pid);
            }
        }
        index += 1;
    }
    members
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_tree_includes_grandchildren_and_group_members() {
        let node = |pid, parent, group| ProcessNode { pid, parent, group };
        let table = [node(10, 1, 10), node(11, 10, 10), node(12, 11, 11), node(13, 1, 10), node(20, 1, 20)];
        let mut tree = process_tree(10, &table);
        tree.sort_unstable();
        assert_eq!(tree, [10, 11, 12, 13]);
    }

    #[cfg(target_os = "macos")]
    #[test]
    fn sees_a_listener_opened_by_this_very_process() {
        let socket = std::net::TcpListener::bind("127.0.0.1:0").expect("bind");
        let port = socket.local_addr().expect("addr").port();
        let me = std::process::id();
        let found = listeners().expect("macOS");
        assert!(found.iter().any(|listener| listener.port == port && listener.pid == me), "falta :{port}");
        drop(socket);
        let found = listeners().expect("macOS");
        assert!(!found.iter().any(|listener| listener.port == port && listener.pid == me));
    }

    #[cfg(target_os = "macos")]
    #[test]
    fn tells_ipv6_listeners_apart() {
        let me = std::process::id();
        let v6 = std::net::TcpListener::bind("[::1]:0").expect("bind");
        let v4 = std::net::TcpListener::bind("127.0.0.1:0").expect("bind");
        assert!(listens_only_on_ipv6(me, v6.local_addr().expect("addr").port()));
        assert!(!listens_only_on_ipv6(me, v4.local_addr().expect("addr").port()));
    }

    #[cfg(target_os = "macos")]
    #[test]
    fn an_outgoing_connection_is_not_a_listener() {
        let server = std::net::TcpListener::bind("127.0.0.1:0").expect("bind");
        let client = std::net::TcpStream::connect(server.local_addr().expect("addr")).expect("connect");
        let port = client.local_addr().expect("addr").port();
        assert!(!listeners().expect("macOS").iter().any(|listener| listener.port == port));
    }

    #[cfg(target_os = "macos")]
    #[test]
    fn reads_its_own_cwd_and_start_time() {
        let me = std::process::id();
        let expected = std::env::current_dir().expect("cwd").canonicalize().expect("canonical");
        assert_eq!(cwd(me).map(std::path::PathBuf::from), Some(expected));
        let age = chrono::Utc::now().timestamp() - started_at(me).expect("start");
        assert!((0..3600).contains(&age), "edad {age}");
    }

    #[cfg(target_os = "macos")]
    #[test]
    fn cpu_time_is_reported_in_real_nanoseconds() {
        let me = std::process::id();
        let before = usage(me).expect("usage").cpu_ns;
        let start = std::time::Instant::now();
        while start.elapsed() < std::time::Duration::from_millis(200) {
            std::hint::black_box(0u64);
        }
        let spent = usage(me).expect("usage").cpu_ns - before;
        // Sin convertir los ticks de Mach saldrían unos 5 ms.
        assert!(spent > 80_000_000, "solo {spent} ns");
        assert!(usage(me).expect("usage").memory_bytes > 0);
    }
}
