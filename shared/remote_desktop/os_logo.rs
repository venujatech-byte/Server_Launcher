use eframe::egui;

pub(super) fn texture(ctx: &egui::Context, os_id: &str) -> Option<egui::TextureHandle> {
    let name = match os_id {
        "alpine" => "alpine-linux",
        "arch" => "arch-linux",
        "elementary" => "elementary-os",
        "endeavour" => "endeavouros",
        "kali" => "kali-linux",
        "linuxmint" => "linux-mint",
        "mx" => "mx-linux",
        "opensuse-leap" | "opensuse-tumbleweed" | "opensuse-slowroll" => "opensuse",
        "pop" => "pop-os",
        "raspbian" => "raspberry-pi-os",
        "rhel" => "red-hat",
        "rocky" => "rocky-linux",
        "sles" | "sled" => "suse",
        "void" => "void-linux",
        "zorin" => "zorin-os",
        other => other,
    };
    let (name, bytes) = logo_bytes(name).map_or(
        ("linux", include_bytes!(concat!(env!("CARGO_MANIFEST_DIR"), "/assets/os-logos/linux.png")).as_slice()),
        |bytes| (name, bytes),
    );
    let id = egui::Id::new(("service-setup-os-logo", name));
    if let Some(texture) = ctx.data(|data| data.get_temp::<egui::TextureHandle>(id)) {
        return Some(texture);
    }
    let rgba = image::load_from_memory_with_format(bytes, image::ImageFormat::Png)
        .ok()?
        .into_rgba8();
    let size = [rgba.width() as usize, rgba.height() as usize];
    let image = egui::ColorImage::from_rgba_unmultiplied(size, rgba.as_raw());
    let texture = ctx.load_texture(name, image, egui::TextureOptions::LINEAR);
    ctx.data_mut(|data| data.insert_temp(id, texture.clone()));
    Some(texture)
}

fn logo_bytes(name: &str) -> Option<&'static [u8]> {
    macro_rules! logos {
        ($($name:literal),* $(,)?) => {
            match name {
                $($name => Some(include_bytes!(concat!(env!("CARGO_MANIFEST_DIR"), "/assets/os-logos/", $name, ".png"))),)*
                _ => None,
            }
        };
    }

    logos!(
        "almalinux", "alpine-linux", "aosc-os", "arch-linux", "archcraft",
        "archlabs", "arcolinux", "artix-linux", "asahi-linux", "biglinux",
        "centos", "coreos", "crystal-linux", "debian", "deepin",
        "devuan", "elementary-os", "endeavouros", "fedora", "freebsd",
        "garuda-linux", "gentoo", "gnu-guix", "hyperbola", "kali-linux",
        "kde-neon", "kubuntu", "linux-mint", "linux", "loc-os",
        "lubuntu", "lxle", "mageia", "mandriva", "manjaro",
        "mx-linux", "netbsd", "nixos", "openbsd", "opensuse",
        "parabola", "parrot-os", "pop-os", "proxmox", "puppy-linux",
        "qubes-os", "raspberry-pi-os", "red-hat", "rocky-linux", "sabayon",
        "slackware", "solus", "suse", "tails", "trisquel",
        "ubuntu-mate", "ubuntu", "void-linux", "windows", "xerolinux",
        "xubuntu", "zorin-os",
    )
}
