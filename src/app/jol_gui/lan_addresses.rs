use std::{io, net::Ipv4Addr};

pub(super) fn private_ipv4_addresses() -> io::Result<Vec<Ipv4Addr>> {
    platform_ipv4_addresses().map(sorted_private_ipv4)
}

fn sorted_private_ipv4(mut addresses: Vec<Ipv4Addr>) -> Vec<Ipv4Addr> {
    addresses.retain(|address| address.is_private() || address.is_link_local());
    addresses.sort_unstable();
    addresses.dedup();
    addresses
}

#[cfg(windows)]
fn platform_ipv4_addresses() -> io::Result<Vec<Ipv4Addr>> {
    use std::{ptr, ptr::NonNull, slice};
    use windows_sys::Win32::{
        NetworkManagement::{
            IpHelper::{
                FreeMibTable, GetIfEntry2, GetUnicastIpAddressTable, MIB_IF_ROW2,
                MIB_UNICASTIPADDRESS_ROW, MIB_UNICASTIPADDRESS_TABLE,
            },
            Ndis::IfOperStatusUp,
        },
        Networking::WinSock::{AF_INET, IpDadStatePreferred},
    };

    struct UnicastTable(NonNull<MIB_UNICASTIPADDRESS_TABLE>);

    impl Drop for UnicastTable {
        fn drop(&mut self) {
            // 이 표는 Windows가 할당했으므로 같은 API 계열의 함수로 해제한다.
            unsafe { FreeMibTable(self.0.as_ptr().cast()) };
        }
    }

    let mut table = ptr::null_mut();
    // 출력 포인터의 저장 공간은 호출이 끝날 때까지 유효하다.
    let status = unsafe { GetUnicastIpAddressTable(AF_INET, &mut table) };
    if status != 0 {
        return Err(io::Error::from_raw_os_error(status as i32));
    }
    let Some(table) = NonNull::new(table).map(UnicastTable) else {
        return Ok(Vec::new());
    };

    // Table은 C 가변 길이 배열이며, 할당과 각 행은 표가 해제될 때까지 유효하다.
    let rows = unsafe {
        let table = table.0.as_ptr();
        let count = ptr::addr_of!((*table).NumEntries).read() as usize;
        let start = ptr::addr_of!((*table).Table).cast::<MIB_UNICASTIPADDRESS_ROW>();
        slice::from_raw_parts(start, count)
    };
    let mut addresses = Vec::with_capacity(rows.len());
    for row in rows {
        if row.DadState != IpDadStatePreferred {
            continue;
        }
        let mut interface = MIB_IF_ROW2 {
            InterfaceIndex: row.InterfaceIndex,
            ..MIB_IF_ROW2::default()
        };
        // 행을 조회하는 동안 Windows가 기록할 수 있는 초기화된 구조체다.
        let status = unsafe { GetIfEntry2(&mut interface) };
        if status != 0 || interface.OperStatus != IfOperStatusUp {
            continue;
        }
        // AF_INET으로 요청했으므로 공용체의 IPv4 멤버에 주소가 들어 있다.
        let octets = unsafe { row.Address.Ipv4.sin_addr.S_un.S_addr }.to_ne_bytes();
        addresses.push(Ipv4Addr::from(octets));
    }
    Ok(addresses)
}

#[cfg(any(target_os = "linux", target_os = "macos"))]
fn platform_ipv4_addresses() -> io::Result<Vec<Ipv4Addr>> {
    use std::ptr;

    struct InterfaceList(*mut libc::ifaddrs);

    impl Drop for InterfaceList {
        fn drop(&mut self) {
            // 목록 전체는 getifaddrs가 할당했으며 시작 포인터로 한 번만 해제한다.
            unsafe { libc::freeifaddrs(self.0) };
        }
    }

    let mut head = ptr::null_mut();
    // 출력 포인터의 저장 공간은 호출이 끝날 때까지 유효하다.
    if unsafe { libc::getifaddrs(&mut head) } != 0 {
        return Err(io::Error::last_os_error());
    }
    if head.is_null() {
        return Ok(Vec::new());
    }
    let list = InterfaceList(head);
    let mut current = list.0;
    let mut addresses = Vec::new();
    let active_flags = (libc::IFF_UP | libc::IFF_RUNNING) as libc::c_uint;
    // 다음 노드와 주소 포인터는 목록이 해제될 때까지 살아 있다.
    while let Some(interface) = unsafe { current.as_ref() } {
        current = interface.ifa_next;
        let address = interface.ifa_addr;
        if interface.ifa_flags & active_flags != active_flags || address.is_null() {
            continue;
        }
        // 원시 포인터로 주소 계열을 읽고, IPv4 구조체는 참조나 정렬 가정 없이 복사한다.
        let family = unsafe { ptr::addr_of!((*address).sa_family).read_unaligned() };
        if libc::c_int::from(family) != libc::AF_INET {
            continue;
        }
        let address = unsafe { address.cast::<libc::sockaddr_in>().read_unaligned() };
        addresses.push(Ipv4Addr::from(address.sin_addr.s_addr.to_ne_bytes()));
    }
    Ok(addresses)
}

#[cfg(not(any(windows, target_os = "linux", target_os = "macos")))]
fn platform_ipv4_addresses() -> io::Result<Vec<Ipv4Addr>> {
    Ok(Vec::new())
}

#[cfg(all(test, tests_app))]
mod tests {
    use super::*;

    #[test]
    fn local_candidates_are_filtered_sorted_and_deduplicated() {
        let private = Ipv4Addr::new(192, 168, 1, 2);
        let link_local = Ipv4Addr::new(169, 254, 1, 2);
        let another_private = Ipv4Addr::new(10, 1, 2, 3);
        let addresses = vec![
            private,
            Ipv4Addr::LOCALHOST,
            link_local,
            Ipv4Addr::new(1, 1, 1, 1),
            private,
            another_private,
            Ipv4Addr::new(224, 0, 0, 1),
            Ipv4Addr::UNSPECIFIED,
            Ipv4Addr::BROADCAST,
        ];

        assert_eq!(
            sorted_private_ipv4(addresses),
            vec![another_private, link_local, private]
        );
    }
}
