macro_rules! cfg_net {
    ($($item:item)*) => {
        $( #[cfg(feature = "net")] $item )*
    };
}

macro_rules! cfg_unix {
    ($($item:item)*) => {
        $( #[cfg(unix)] $item )*
    };
}

cfg_net! {
    pub struct TcpStream {
        fd: i32,
    }

    impl TcpStream {
        pub fn connect(addr: &str) -> TcpStream {
            let _ = addr;
            TcpStream { fd: 3 }
        }
    }

    cfg_unix! {
        /// Returns the raw file descriptor.
        pub fn raw_fd(s: &TcpStream) -> i32 {
            s.fd
        }

        pub mod uds {
            pub fn bind(path: &str) -> bool {
                !path.is_empty()
            }
        }
    }

    route_table! {
        "/connect" => connect_handler,
        "/close" => close_handler,
    }
}
