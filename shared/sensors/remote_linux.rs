// The launchers use different RAPL package filters. Keep the collector a static
// string and preserve even its whitespace-only lines when editors trim spaces.
macro_rules! remote_linux_sensor_script {
    ($rapl_filter:literal) => {
        concat!(r#"
import os, glob, json, time, sys, math, subprocess, ipaddress, platform
remote_system = platform.system() or "unknown"
if remote_system != "Linux":
    print(json.dumps({"error": f"Remote sensor collection currently supports Linux hosts; detected {remote_system}."}))
    sys.exit(0)
collect_processes = len(sys.argv) > 1 and sys.argv[1] == "1"
collect_process_network = collect_processes and len(sys.argv) > 2 and sys.argv[2] == "1"
collect_network_details = len(sys.argv) > 3 and sys.argv[3] == "1"

def read_cpu_stats():
    cpus = {}
    try:
        with open("/proc/stat") as f:
            for line in f:
                if line.startswith("cpu"):
                    p = line.split()
                    name = p[0]
                    vals = [float(x) for x in p[1:]]
                    idle = vals[3] + (vals[4] if len(vals) > 4 else 0.0)
                    total = sum(vals)
                    cpus[name] = (total, idle)
    except:
        pass
    return cpus

def read_disk_stats():
    d = {}
    try:
        with open("/proc/diskstats") as f:
            for line in f:
                p = line.split()
                if len(p) >= 10:
                    try:
                        r_b = int(p[5]) * 512
                        w_b = int(p[9]) * 512
                        if r_b >= 0 and w_b >= 0:
                            d[p[2]] = (r_b, w_b)
                    except ValueError:
                        continue
    except OSError:
        pass
    return d

def read_net_dev():
    nets = {}
    valid = True
    try:
        with open("/proc/net/dev") as f:
            for line in f:
                if ":" in line:
                    ifname, counters = line.rsplit(":", 1)
                    fields = counters.split()
                    if not ifname.strip() or len(fields) < 9:
                        valid = False
                        continue
                    try:
                        rx = int(fields[0])
                        tx = int(fields[8])
                        if rx < 0 or tx < 0:
                            valid = False
                            continue
                        nets[ifname.strip()] = (rx, tx)
                    except ValueError:
                        valid = False
    except OSError:
        valid = False
    return nets, valid and bool(nets)

def read_proc_start_marker(pid):
    try:
        with open("/proc/" + str(pid) + "/stat") as stat_file:
            return int(stat_file.read().rsplit(")", 1)[1].split()[19])
    except (OSError, ValueError, IndexError):
        return None

def read_proc_cpu_sample(pid):
    try:
        with open("/proc/" + str(pid) + "/stat") as stat_file:
            fields = stat_file.read().rsplit(")", 1)[1].split()
        return (int(fields[19]), int(fields[11]) + int(fields[12]), time.monotonic(), fields[0])
    except (OSError, ValueError, IndexError):
        return None

def process_state_label(state):
    return {"R": "Running", "S": "Sleeping", "D": "Uninterruptible sleep",
            "T": "Stopped", "t": "Tracing stop", "Z": "Zombie",
            "X": "Dead", "x": "Dead", "I": "Idle", "P": "Parked"}.get(state, "Unknown")

def process_cpu_rate(previous, current, final_start, ticks_per_second):
    if (ticks_per_second is None or ticks_per_second <= 0 or previous is None or current is None or final_start is None
            or previous[0] != current[0] or current[0] != final_start
            or current[1] < previous[1] or current[2] <= previous[2]):
        return None
    return 100.0 * (current[1] - previous[1]) / ticks_per_second / (current[2] - previous[2])

def read_proc_io_map(pids):
    pio = {}
    for pid in pids:
        try:
            start = read_proc_start_marker(pid)
            with open("/proc/" + str(pid) + "/io") as f:
                dr = 0; dw = 0
                for l in f:
                    if l.startswith("read_bytes:"): dr = int(l.split()[1])
                    elif l.startswith("write_bytes:"): dw = int(l.split()[1])
            sampled_at = time.monotonic()
            if start is not None and start == read_proc_start_marker(pid):
                pio[pid] = (start, dr, dw, sampled_at)
        except:
            pass
    return pio

def read_proc_net_map():
    counters = {}
    try:
        for line in os.popen("ss -tinpHO 2>/dev/null").read().splitlines():
            fields = line.split()
            sent = next((int(f.split(":", 1)[1]) for f in fields if f.startswith("bytes_sent:")), 0)
            received = next((int(f.split(":", 1)[1]) for f in fields if f.startswith("bytes_received:")), 0)
            pids = set()
            rest = line
            while "pid=" in rest:
                rest = rest.split("pid=", 1)[1]
                digits = ""
                for c in rest:
                    if not c.isdigit():
                        break
                    digits += c
                if not digits:
                    break
                pids.add(int(digits))
                rest = rest[len(digits):]
            for pid in pids:
                start = read_proc_start_marker(pid)
                if start is None:
                    continue
                previous = counters.get(pid)
                if previous is not None and previous[0] != start:
                    counters.pop(pid, None)
                    continue
                old_rx, old_tx = previous[1:] if previous else (0, 0)
                counters[pid] = (start, old_rx + received, old_tx + sent)
    except:
        pass
    return counters

def count_visible_processes():
    try:
        with os.scandir("/proc") as entries:
            return sum(1 for entry in entries if entry.name.isdigit())
    except OSError:
        return None

process_count = count_visible_processes()
t_start = time.time()
c1 = read_cpu_stats()
d1 = read_disk_stats()
d1_at = time.monotonic()
n1, n1_available = read_net_dev()
n1_at = time.monotonic()
init_pids = []
if collect_processes:
    try:
        for line in os.popen("ps -eo pid --sort=-pcpu 2>/dev/null").read().strip().split("\n")[1:]:
            p = line.strip()
            if p.isdigit():
                init_pids.append(int(p))
    except:
        pass
p1_io = read_proc_io_map(init_pids)
p1_cpu = {}
for pid in init_pids:
    sample = read_proc_cpu_sample(pid)
    if sample is not None:
        p1_cpu[pid] = sample
try:
    cpu_ticks_per_second = os.sysconf("SC_CLK_TCK")
    if cpu_ticks_per_second <= 0:
        cpu_ticks_per_second = None
except (OSError, ValueError):
    cpu_ticks_per_second = None
p1_net = read_proc_net_map() if collect_process_network else {}
p1_net_at = time.monotonic()
rapl_sources = []
rapl_e1 = {}
for p in sorted(set(glob.glob("/sys/class/powercap/*/energy_uj") + glob.glob("/sys/class/powercap/*/*/energy_uj"))):
    try:
        name = open(os.path.join(os.path.dirname(p), "name")).read().strip().lower()
        if "#, $rapl_filter, r#":
            continue
        rapl_sources.append(p)
        rapl_e1[p] = (int(open(p).read().strip()), time.monotonic())
    except:
        pass

mem = {}
try:
    with open("/proc/meminfo") as f:
        for line in f:
            p = line.split(":")
            if len(p) == 2:
                mem[p[0].strip()] = int(p[1].strip().split()[0]) * 1024
except:
    pass

cpu_model = "Remote CPU"
cores = 0
try:
    with open("/proc/cpuinfo") as f:
        for line in f:
            if "model name" in line and cpu_model == "Remote CPU":
                cpu_model = line.split(":")[1].strip()
            if "processor" in line:
                cores += 1
except:
    pass
if cores <= 0:
    cores = os.cpu_count() or 0

def read_cpu_frequencies():
    by_cpu = {}
    for attribute in ("scaling_cur_freq", "cpuinfo_cur_freq"):
        for path in glob.glob("/sys/devices/system/cpu/cpu[0-9]*/cpufreq/" + attribute):
            try:
                name = path.split("/")[-3]
                if not name.startswith("cpu") or not name[3:].isdigit():
                    continue
                index = int(name[3:])
                if index in by_cpu:
                    continue
                mhz = int(open(path).read().strip()) // 1000
                if mhz > 0:
                    by_cpu[index] = mhz
            except (OSError, ValueError, IndexError):
                pass
    try:
        processor = None
        with open("/proc/cpuinfo") as f:
            for line in f:
                key, sep, value = line.partition(":")
                if not sep:
                    continue
                key, value = key.strip(), value.strip()
                if key == "processor":
                    processor = int(value) if value.isdigit() else None
                elif key == "cpu MHz" and processor is not None and processor not in by_cpu:
                    try:
                        mhz = int(float(value))
                        if mhz > 0:
                            by_cpu[processor] = mhz
                    except (ValueError, OverflowError):
                        pass
    except OSError:
        pass
    return [by_cpu.get(index, 0) for index in range(max(by_cpu, default=-1) + 1)]

cpu_freqs = read_cpu_frequencies()

cpu_power_cap = None
cpu_power_caps = []
name_paths = glob.glob("/sys/class/powercap/*/name") + glob.glob("/sys/class/powercap/*/*/name")
for name_path in sorted({os.path.realpath(path) for path in name_paths}):
    try:
        name = open(name_path).read().strip().lower()
    except OSError:
        continue
    if not name.startswith(("package", "cpu package")):
        continue
    zone = os.path.dirname(name_path)
    try:
        enabled_path = os.path.join(zone, "enabled")
        if os.path.isfile(enabled_path) and open(enabled_path).read().strip() == "0":
            raise ValueError("package power cap disabled")
        for constraint in glob.glob(os.path.join(zone, "constraint_*_name")):
            if open(constraint).read().strip() == "long_term":
                value = int(open(constraint[:-5] + "_power_limit_uw").read().strip()) / 1e6
                if not math.isfinite(value) or value < 0:
                    raise ValueError("invalid power cap")
                cpu_power_caps.append(value)
                break
        else:
            raise ValueError("long-term power cap unavailable")
    except (OSError, ValueError):
        cpu_power_caps.clear()
        break
if cpu_power_caps:
    total_cpu_power_cap = sum(cpu_power_caps)
    if math.isfinite(total_cpu_power_cap):
        cpu_power_cap = total_cpu_power_cap

cpu_power = None

disks = []
try:
    for line in os.popen("df -B1 -x tmpfs -x devtmpfs -x squashfs").read().strip().split("\n")[1:]:
        p = line.split()
        if len(p) >= 6:
            disks.append({"name": p[0], "total": int(p[1]), "used": int(p[2]), "avail": int(p[3]), "mount": p[5]})
except:
    pass

def read_optional_text(path):
    try:
        with open(path) as f:
            return f.read().strip()
    except (OSError, UnicodeError):
        return None

def millidegrees_to_celsius(value):
    return value / 1000.0

temps = []
fans = []
for hw in glob.glob("/sys/class/hwmon/hwmon*"):
    name = read_optional_text(hw + "/name") or os.path.basename(hw)
    for inp in glob.glob(hw + "/fan*_input"):
        try:
            rpm = float(open(inp).read().strip())
            if math.isfinite(rpm) and 0 <= rpm <= 100000:
                lbl = read_optional_text(inp.replace("_input", "_label")) or os.path.basename(inp).replace("_input", "")
                fans.append({"chip": name, "label": lbl, "rpm": rpm})
        except:
            pass
    for inp in glob.glob(hw + "/temp*_input"):
        lbl_p = inp.replace("_input", "_label")
        lbl = read_optional_text(lbl_p) or os.path.basename(inp)
        crit_p = inp.replace("_input", "_crit")
        crit = None
        if os.path.exists(crit_p):
            try:
                rc = float(open(crit_p).read().strip())
                crit = millidegrees_to_celsius(rc)
            except:
                pass
        max_p = inp.replace("_input", "_max")
        tmax = None
        if os.path.exists(max_p):
            try:
                rm = float(open(max_p).read().strip())
                tmax = millidegrees_to_celsius(rm)
            except:
                pass
        try:
            raw_t = float(open(inp).read().strip())
            t = millidegrees_to_celsius(raw_t)
            if -40 <= t <= 150:
                temps.append({"chip": name, "label": lbl, "temp": round(t, 1), "crit": crit, "max": tmax})
        except:
            pass
if len(temps) < 3:
    for tz in glob.glob("/sys/class/thermal/thermal_zone*"):
        try:
            type_lbl = open(tz + "/type").read().strip() if os.path.exists(tz + "/type") else os.path.basename(tz)
            raw_t = float(open(tz + "/temp").read().strip())
            t = millidegrees_to_celsius(raw_t)
            if -40 <= t <= 150:
                temps.append({"chip": "thermal_zone", "label": type_lbl, "temp": round(t, 1)})
        except:
            pass

def normalize_pci_address(address):
    try:
        domain, bus, slot = address.strip().split(":")
        device, function = slot.split(".")
        domain, bus, device, function = (int(value, 16) for value in (domain, bus, device, function))
        if not (0 <= domain <= 0xffff and 0 <= bus <= 0xff and 0 <= device <= 0x1f and 0 <= function <= 7):
            return None
        return f"{domain:04x}:{bus:02x}:{device:02x}.{function:x}"
    except (ValueError, AttributeError):
        return None

def nvidia_number(value, minimum=0.0, maximum=1e12, integer=False):
    try:
        number = float(value)
        if not math.isfinite(number) or not minimum <= number <= maximum:
            return None
        return int(number) if integer else number
    except (ValueError, TypeError, OverflowError):
        return None

gpus = []
nvidia_devices = set()
try:
    cmd = "nvidia-smi --query-gpu=name,temperature.gpu,utilization.gpu,memory.used,memory.total,clocks.current.graphics,clocks.current.memory,power.draw,power.limit,pci.bus_id --format=csv,noheader,nounits 2>/dev/null"
    for line in os.popen(cmd).read().strip().split("\n"):
        parts = [x.strip() for x in line.split(",")]
        if len(parts) >= 10:
            address = normalize_pci_address(parts[9])
            if address:
                nvidia_devices.add(address)
            gpus.append({
                "device_path": "pci:" + address if address else "",
                "name": parts[0],
                "temp": nvidia_number(parts[1], -40.0, 150.0),
                "load": nvidia_number(parts[2], 0.0, 100.0),
                "mem_used": nvidia_number(parts[3], integer=True),
                "mem_total": nvidia_number(parts[4], integer=True),
                "clock_mhz": nvidia_number(parts[5], maximum=4294967295, integer=True),
                "mem_clock_mhz": nvidia_number(parts[6], maximum=4294967295, integer=True),
                "power_watts": nvidia_number(parts[7]),
                "power_limit_watts": nvidia_number(parts[8]),
                "driver": "NVIDIA Proprietary"
            })
except:
    pass

for card in sorted(glob.glob("/sys/class/drm/card[0-9]*")):
    if "-" not in os.path.basename(card):
        vendor_p = card + "/device/vendor"
        v = (read_optional_text(vendor_p) or "").lower()
        address = normalize_pci_address(os.path.basename(os.path.realpath(card + "/device")))
        if v == "0x10de" and address in nvidia_devices:
            continue
        drv_p = card + "/device/driver"
        try:
            drv_name = os.path.basename(os.readlink(drv_p))
        except OSError:
            drv_name = ""
        v_name = "Intel Graphics" if v == "0x8086" else ("AMD Radeon Graphics" if v == "0x1002" else ("VirtIO GPU" if v == "0x1af4" else ("VMware SVGA II" if v == "0x15ad" else ("QEMU Standard VGA" if v == "0x1234" else ("ASPEED Graphics (BMC)" if v == "0x1a03" else ("Integrated / Linux GPU" if not drv_name else drv_name.upper() + " GPU"))))))
        act_freq = None
        for f in ["gt_act_freq_mhz", "gt_cur_freq_mhz", "gt/gt0/rps_act_freq_mhz", "gt/gt0/rps_cur_freq_mhz"]:
            if os.path.exists(card + "/" + f):
                try: act_freq = int(open(card + "/" + f).read().strip()); break
                except: pass
        load = None
        try:
            value = float(open(card + "/device/gpu_busy_percent").read().strip())
            if 0 <= value <= 100: load = value
        except: pass

        def memory_mb(*names):
            for name in names:
                try:
                    return int(open(card + "/device/" + name).read().strip()) // (1024 * 1024)
                except:
                    pass
            return None
        mem_used = memory_mb("mem_info_vram_used", "mem_info_lmem_used")
        mem_total = memory_mb("mem_info_vram_total", "mem_info_lmem_total")

        p_watts = None
        mem_clk = None
        c_temp = None
        for hw in glob.glob(card + "/device/hwmon/hwmon*"):
            for tin in glob.glob(hw + "/temp1_input") + glob.glob(hw + "/temp2_input"):
                try:
                    raw_t = float(open(tin).read().strip())
                    c_temp = round(millidegrees_to_celsius(raw_t), 1)
                    break
                except: pass
            for pin in glob.glob(hw + "/power1_average") + glob.glob(hw + "/power1_input"):
                try:
                    p_watts = round(int(open(pin).read().strip()) / 1e6, 2)
                    break
                except: pass
            if not act_freq and os.path.exists(hw + "/freq1_input"):
                try: act_freq = int(open(hw + "/freq1_input").read().strip()) // 1000000
                except: pass
            if os.path.exists(hw + "/freq2_input"):
                try: mem_clk = int(open(hw + "/freq2_input").read().strip()) // 1000000
                except: pass

        gpus.append({
            "device_path": os.path.realpath(card + "/device"),
            "name": v_name,
            "temp": c_temp,
            "load": load,
            "mem_used": mem_used,
            "mem_total": mem_total,
            "clock_mhz": act_freq,
            "mem_clock_mhz": mem_clk,
            "power_watts": p_watts,
            "power_limit_watts": None,
            "driver": "Linux DRM (" + (drv_name if drv_name else "Kernel") + ")"
        })

if not gpus:
    for pci in sorted(glob.glob("/sys/bus/pci/devices/*")):
        if os.path.exists(pci + "/class"):
            try:
                cls = open(pci + "/class").read().strip()
                if cls.startswith("0x03"):
                    v = open(pci + "/vendor").read().strip().lower() if os.path.exists(pci + "/vendor") else ""
                    v_name = "Intel Graphics" if v == "0x8086" else ("AMD Radeon" if v == "0x1002" else ("NVIDIA Controller" if v == "0x10de" else ("VirtIO GPU" if v == "0x1af4" else "PCI Display Controller")))
                    drv_name = os.path.basename(os.readlink(pci + "/driver")) if os.path.islink(pci + "/driver") else "PCI"
                    gpus.append({
                        "name": v_name, "temp": None, "load": None, "mem_used": None, "mem_total": None,
                        "clock_mhz": None, "mem_clock_mhz": None, "power_watts": None, "power_limit_watts": None,
                        "driver": "PCI Display (" + drv_name + ")"
                    })
            except: pass

ac_online = None
ac_states = []
batteries = []
charge_limit = None
for ps in sorted(glob.glob("/sys/class/power_supply/*")):
    t = (read_optional_text(ps + "/type") or "").lower()
    name = os.path.basename(ps).lower()
    if t in ["mains", "ac", "adp"] or (t != "battery" and name.startswith("ac")):
        value = read_optional_text(ps + "/online")
        ac_states.append(True if value == "1" else False if value == "0" else None)
    elif t == "battery" or name.startswith("bat"):
        if read_optional_text(ps + "/present") == "0":
            continue
        status = read_optional_text(ps + "/status") or "Unknown"
        cap = None
        try:
            value = float(read_optional_text(ps + "/capacity"))
            if 0.0 <= value <= 100.0:
                cap = value
        except (TypeError, ValueError, OverflowError):
            pass
"#, "        ", r#"
        volt = None
        try:
            value = int(open(ps + "/voltage_now").read().strip()) / 1e6
            if value > 0:
                volt = value
        except:
            pass
        nominal_volt = None
        for vf in ["voltage_min_design", "voltage_design", "voltage_nominal"]:
            try:
                value = int(open(ps + "/" + vf).read().strip()) / 1e6
                if value > 0:
                    nominal_volt = value
                    break
            except:
                pass
"#, "            ", r#"
        p_watts = None
        if os.path.exists(ps + "/power_now"):
            try: p_watts = round(int(open(ps + "/power_now").read().strip()) / 1e6, 2)
            except: pass
        elif volt is not None and os.path.exists(ps + "/current_now"):
            try:
                curr = int(open(ps + "/current_now").read().strip()) / 1e6
                p_watts = round(curr * volt, 2)
            except: pass
"#, "            ", r#"
        energy_wh = None
        energy_full_wh = None
        energy_design_wh = None
        energy_estimated = False
        if os.path.exists(ps + "/energy_now"):
            try: energy_wh = round(int(open(ps + "/energy_now").read().strip()) / 1e6, 2)
            except: pass
        elif nominal_volt is not None and os.path.exists(ps + "/charge_now"):
            try:
                energy_wh = round((int(open(ps + "/charge_now").read().strip()) / 1e6) * nominal_volt, 2)
                energy_estimated = True
            except: pass
"#, "            ", r#"
        if os.path.exists(ps + "/energy_full"):
            try: energy_full_wh = round(int(open(ps + "/energy_full").read().strip()) / 1e6, 2)
            except: pass
        elif nominal_volt is not None and os.path.exists(ps + "/charge_full"):
            try:
                energy_full_wh = round((int(open(ps + "/charge_full").read().strip()) / 1e6) * nominal_volt, 2)
                energy_estimated = True
            except: pass
"#, "            ", r#"
        if os.path.exists(ps + "/energy_full_design"):
            try: energy_design_wh = round(int(open(ps + "/energy_full_design").read().strip()) / 1e6, 2)
            except: pass
        elif nominal_volt is not None and os.path.exists(ps + "/charge_full_design"):
            try:
                energy_design_wh = round((int(open(ps + "/charge_full_design").read().strip()) / 1e6) * nominal_volt, 2)
                energy_estimated = True
            except: pass

        health = None
        if energy_full_wh and energy_design_wh and energy_design_wh > 0:
            health = round(min(100.0, (energy_full_wh / energy_design_wh) * 100.0), 1)
        elif os.path.exists(ps + "/charge_full") and os.path.exists(ps + "/charge_full_design"):
            try:
                cf = int(open(ps + "/charge_full").read().strip())
                cd = int(open(ps + "/charge_full_design").read().strip())
                if cd > 0: health = round(min(100.0, (cf / cd) * 100.0), 1)
            except: pass
"#, "            ", r#"
        cycles = None
        if os.path.exists(ps + "/cycle_count"):
            try:
                c = int(open(ps + "/cycle_count").read().strip())
                if c >= 0: cycles = c
            except: pass
"#, "            ", r#"
        tech = read_optional_text(ps + "/technology") or ""
        model = read_optional_text(ps + "/model_name") or ""
        mfg = read_optional_text(ps + "/manufacturer") or ""
        if os.path.exists(ps + "/charge_control_end_threshold"):
            try:
                cl = int(open(ps + "/charge_control_end_threshold").read().strip())
                if 1 <= cl <= 100: charge_limit = cl
            except: pass
"#, "        ", r#"
        batteries.append({
            "device_id": os.path.basename(ps),
            "name": os.path.basename(ps),
            "status": status,
            "capacity_pct": cap,
            "power_watts": p_watts,
            "voltage_volts": volt,
            "energy_wh": energy_wh,
            "energy_full_wh": energy_full_wh,
            "energy_design_wh": energy_design_wh,
            "energy_estimated": energy_estimated,
            "health_pct": health,
            "cycle_count": cycles,
            "technology": tech,
            "model_name": model,
            "manufacturer": mfg
        })


if True in ac_states:
    ac_online = True
elif ac_states and all(state is False for state in ac_states):
    ac_online = False

t_elapsed = time.time() - t_start
if t_elapsed < 0.12:
    time.sleep(0.12 - t_elapsed)
c2 = read_cpu_stats()
d2 = read_disk_stats()
d2_at = time.monotonic()
n2, n2_available = read_net_dev()
n_stats_available = n1_available and n2_available
n2_at = time.monotonic()
t_disk_elapsed = max(d2_at - d1_at, 0.001)
t_net_elapsed = max(n2_at - n1_at, 0.001)
p2_net = read_proc_net_map() if collect_process_network else {}
p2_net_at = time.monotonic()
proc_net_elapsed = max(p2_net_at - p1_net_at, 0.001)

def read_network_addresses():
    try:
        output = subprocess.run(["ip", "-j", "address", "show"], capture_output=True, text=True, timeout=2, check=True)
        entries = json.loads(output.stdout)
        if not isinstance(entries, list):
            return {}
    except (OSError, ValueError, subprocess.SubprocessError):
        return {}
    addresses = {}
    for entry in entries:
        if not isinstance(entry, dict) or not isinstance(entry.get("ifname"), str):
            continue
        found = {"inet": [], "inet6": []}
        items = entry.get("addr_info")
        if not isinstance(items, list):
            continue
        for item in items:
            if not isinstance(item, dict) or item.get("family") not in ("inet", "inet6"):
                continue
            try:
                interface = ipaddress.ip_interface(str(item["local"]) + "/" + str(item["prefixlen"]))
                if (item["family"] == "inet") != (interface.version == 4):
                    continue
                found[item["family"]].append((item.get("scope") != "global", str(interface)))
            except (KeyError, TypeError, ValueError):
                continue
        addresses[entry["ifname"]] = {family: min(values)[1] if values else None for family, values in found.items()}
    return addresses

network_addresses = read_network_addresses() if collect_network_details else {}
networks = []
network_rates_available = n_stats_available and bool(n2) and all(
    ifname in n1 and rx2 >= n1[ifname][0] and tx2 >= n1[ifname][1]
    for ifname, (rx2, tx2) in n2.items()
)
total_rx_rate = 0.0
total_tx_rate = 0.0
for ifname, (rx2, tx2) in n2.items():
    rx1, tx1 = n1.get(ifname, (rx2, tx2))
    rx_rate = max(0.0, (rx2 - rx1) / t_net_elapsed)
    tx_rate = max(0.0, (tx2 - tx1) / t_net_elapsed)
    total_rx_rate += rx_rate
    total_tx_rate += tx_rate
    interface_path = "/sys/class/net/" + ifname
    is_wl = os.path.exists(interface_path + "/wireless") or os.path.exists(interface_path + "/phy80211")
    mtu_text = read_optional_text(interface_path + "/mtu")
    try:
        mtu = int(mtu_text) if mtu_text is not None else None
        if mtu is not None and not 0 < mtu <= 4294967295:
            mtu = None
    except (TypeError, ValueError):
        mtu = None
    networks.append({
        "name": ifname,
        "rx_bytes": rx2,
        "tx_bytes": tx2,
        "rx_rate": rx_rate,
        "tx_rate": tx_rate,
        "is_wireless": is_wl,
        "link_state": read_optional_text(interface_path + "/operstate"),
        "mac_address": read_optional_text(interface_path + "/address"),
        "mtu": mtu,
        "ipv4": network_addresses.get(ifname, {}).get("inet"),
        "ipv6": network_addresses.get(ifname, {}).get("inet6")
    })

if rapl_sources and len(rapl_e1) == len(rapl_sources):
    package_watts = []
    for p, (e1, sampled_at) in rapl_e1.items():
        try:
            e2 = int(open(p).read().strip())
            dt = time.monotonic() - sampled_at
            if dt <= 0.05 or e2 < e1:
                break
            watts = (e2 - e1) / 1e6 / dt
            if not math.isfinite(watts) or watts < 0.0:
                break
            package_watts.append(watts)
        except:
            break
    if len(package_watts) == len(rapl_sources):
        cpu_power = round(sum(package_watts), 2)

if cpu_power is None and len(rapl_sources) <= 1:
    for hw in glob.glob("/sys/class/hwmon/hwmon*"):
        name = (read_optional_text(hw + "/name") or "").lower()
        if any(k in name for k in ["coretemp", "k10temp", "zenpower", "cpu", "rapl", "fam15h", "acpitz"]):
            for pin in glob.glob(hw + "/power*_input") + glob.glob(hw + "/power*_average"):
                try:
                    label_path = pin.rsplit("_", 1)[0] + "_label"
                    label = open(label_path).read().strip().lower()
                    if not (label.startswith("package") or label.startswith("cpu package")):
                        continue
                    v = int(open(pin).read().strip()) / 1e6
                    if math.isfinite(v) and v >= 0.0:
                        cpu_power = round(v, 2)
                        break
                except:
                    pass
            if cpu_power is not None:
                break

disk_rates = {}
for dev, (r2, w2) in d2.items():
    if dev in d1:
        r1, w1 = d1[dev]
        if r2 >= r1 and w2 >= w1 and t_disk_elapsed > 0:
            disk_rates[dev] = ((r2 - r1) / t_disk_elapsed, (w2 - w1) / t_disk_elapsed, r2, w2)

def disk_rate_for_source(source, rates):
    if not source.startswith("/dev/"):
        return None
    device = os.path.basename(os.path.realpath(source))
    return rates.get(device)

for d in disks:
    st = disk_rate_for_source(d["name"], disk_rates)
    d["read_rate"] = st[0] if st else None
    d["write_rate"] = st[1] if st else None
    d["total_read"] = st[2] if st else 0
    d["total_write"] = st[3] if st else 0

def is_base_block_device(device):
    if device.startswith(("loop", "ram", "zram", "dm-", "nbd", "sr")) or (device.startswith("mmcblk") and "boot" in device):
        return False
    path = "/sys/class/block/" + device
    if not os.path.isdir(path) or os.path.exists(path + "/partition"):
        return False
    try:
        return not os.listdir(path + "/slaves")
    except OSError:
        return False

def mounted_disk_totals(mounts, rates):
    devices = {os.path.basename(os.path.realpath(mount["name"]))
               for mount in mounts if mount["name"].startswith("/dev/")}
    if not devices or not all(device in rates for device in devices):
        return None, None
    return (sum(rates[device][0] for device in devices),
            sum(rates[device][1] for device in devices))

base_devices = [dev for dev in d2 if is_base_block_device(dev)]
if base_devices:
    if all(dev in disk_rates for dev in base_devices):
        tot_disk_read_rate = sum(disk_rates[dev][0] for dev in base_devices)
        tot_disk_write_rate = sum(disk_rates[dev][1] for dev in base_devices)
    else:
        tot_disk_read_rate, tot_disk_write_rate = None, None
else:
    tot_disk_read_rate, tot_disk_write_rate = mounted_disk_totals(disks, disk_rates)

cpu_usage = None
if "cpu" in c1 and "cpu" in c2:
    td = c2["cpu"][0] - c1["cpu"][0]
    id_d = c2["cpu"][1] - c1["cpu"][1]
    if td > 0:
        cpu_usage = max(0.0, min(100.0, round(100.0 * (1.0 - id_d / td), 1)))

cpu_core_usages = []
core_indices = [int(key[3:]) for key in set(c1) | set(c2) if key.startswith("cpu") and key[3:].isdigit()]
for idx in range(max(core_indices, default=-1) + 1):
    key = f"cpu{idx}"
    if key not in c1 or key not in c2:
        cpu_core_usages.append(None)
        continue
    td = c2[key][0] - c1[key][0]
    id_d = c2[key][1] - c1[key][1]
    if td > 0:
        cpu_core_usages.append(max(0.0, min(100.0, round(100.0 * (1.0 - id_d / td), 1))))
    else:
        cpu_core_usages.append(None)

active_sockets = None
proc_ports = {}
try:
    socket_output = os.popen("ss -tulpn 2>/dev/null || ss -tunaep 2>/dev/null").read().strip()
    if socket_output:
        active_sockets = []
    for line in socket_output.split("\n")[1:40]:
        parts = line.split()
        if len(parts) >= 5:
            proto = parts[0].upper()
            laddr = parts[4]
            port = ":" + laddr.rsplit(":", 1)[-1] if ":" in laddr else laddr
            status = parts[1] if len(parts) > 1 and parts[1].isupper() else "LISTEN"
            pname = "service"
            p_id = None
            if "users:((\"" in line:
                try:
                    pname = line.split("users:((\"")[1].split("\"")[0]
                except:
                    pass
            elif "users:((" in line:
                try:
                    pname = line.split("users:((")[1].split(",")[0].strip("\"").strip()
                except:
                    pass
            if "pid=" in line:
                try:
                    p_id = int(line.split("pid=")[1].split(",")[0].split(")")[0])
                    if p_id not in proc_ports and port:
                        proc_ports[p_id] = port
                except:
                    pass
            active_sockets.append({"process": pname, "proto": proto, "port": port, "status": status})
except:
    pass

top_apps = []
if collect_processes:
    try:
        for line in os.popen("ps -eo pid,pcpu,pmem,rss,comm --sort=-pcpu 2>/dev/null").read().strip().split("\n")[1:]:
            p = line.split()
            if len(p) >= 5:
                try:
                    pid = int(p[0])
                    cpu = None
                    rss_bytes = int(p[3]) * 1024
                    comm = " ".join(p[4:])

                    cpu_sample = read_proc_cpu_sample(pid)
                    start_marker = cpu_sample[0] if cpu_sample is not None else read_proc_start_marker(pid)
                    network = p2_net.get(pid)
                    rx2, tx2 = network[1:] if network and network[0] == start_marker else (0, 0)
                    dr2 = 0
                    dw2 = 0
                    io_sampled_at = None
                    try:
                        with open("/proc/" + str(pid) + "/io") as fio:
                            for ioline in fio:
                                if ioline.startswith("read_bytes:"): dr2 = int(ioline.split()[1])
                                elif ioline.startswith("write_bytes:"): dw2 = int(ioline.split()[1])
                        io_sampled_at = time.monotonic()
                    except:
                        pass

                    previous_network = p1_net.get(pid)
                    if (start_marker is not None and network and network[0] == start_marker
                            and previous_network and previous_network[0] == start_marker):
                        _, rx1, tx1 = previous_network
                        net_rate = (max(0, rx2 - rx1) + max(0, tx2 - tx1)) / proc_net_elapsed
                        net_rate_available = proc_net_elapsed > 0
                    else:
                        net_rate = 0.0
                        net_rate_available = False
                    dr_rate = 0.0
                    dw_rate = 0.0
                    disk_rate = 0.0
                    disk_rate_available = False
                    current_start = read_proc_start_marker(pid)
                    cpu = process_cpu_rate(p1_cpu.get(pid), cpu_sample, current_start, cpu_ticks_per_second)
                    prior_io = p1_io.get(pid)
                    if (start_marker is not None and start_marker == current_start
                            and io_sampled_at is not None and prior_io is not None and prior_io[0] == start_marker):
                        _, dr1, dw1, previous_io_at = prior_io
                        io_elapsed = max(io_sampled_at - previous_io_at, 0.001)
                        dr_rate = max(0.0, (dr2 - dr1) / io_elapsed)
                        dw_rate = max(0.0, (dw2 - dw1) / io_elapsed)
                        disk_rate = dr_rate + dw_rate
                        disk_rate_available = io_elapsed > 0

                    port = proc_ports.get(pid)
                    top_apps.append({
                        "pid": pid,
                        "start_marker": start_marker,
                        "cpu": cpu,
                        "mem_bytes": rss_bytes,
                        "name": comm,
                        "status": process_state_label(cpu_sample[3]) if cpu_sample is not None and start_marker == current_start else "Unknown",
                        "net_rx_bytes": rx2,
                        "net_tx_bytes": tx2,
                        "net_counters_available": network is not None and network[0] == start_marker,
                        "net_rate": net_rate,
                        "net_rate_available": net_rate_available,
                        "disk_read_bytes": dr2,
                        "disk_write_bytes": dw2,
                        "disk_read_rate": dr_rate,
                        "disk_write_rate": dw_rate,
                        "disk_rate": disk_rate,
                        "disk_rate_available": disk_rate_available,
                        "port": port
                    })
                except:
                    pass
    except:
        pass

os_name = ""
os_version = ""
try:
    with open("/etc/os-release") as f:
        for line in f:
            if line.startswith("NAME="):
                os_name = line.split("=", 1)[1].strip().strip("\"")
            elif line.startswith("VERSION_ID="):
                os_version = line.split("=", 1)[1].strip().strip("\"")
except:
    pass
if not os_name:
    try:
        import platform
        os_name = platform.system()
        os_version = platform.release()
    except:
        pass

uptime = 0
try:
    with open("/proc/uptime") as f:
        uptime = int(float(f.read().split()[0]))
except:
    pass

socket_stats = None
try:
    with open("/proc/net/sockstat") as f:
        values = {}
        for line in f:
            fields = line.split()
            if line.startswith("sockets: used"):
                values["total"] = int(fields[2])
            elif line.startswith("TCP: inuse"):
                values["tcp"] = int(fields[2])
            elif line.startswith("UDP: inuse"):
                values["udp"] = int(fields[2])
        if all(key in values for key in ("total", "tcp", "udp")):
            socket_stats = [max(values["total"], values["tcp"] + values["udp"]), values["tcp"], values["udp"]]
except:
    pass

def disk_discard_supported(path):
    try:
        with open(path + "/queue/discard_max_bytes") as value:
            return int(value.read().strip()) > 0
    except (OSError, ValueError):
        return None

def disk_bus_interface(path):
    subsystem = path + "/device/subsystem"
    return os.path.basename(os.path.realpath(subsystem)).upper() if os.path.exists(subsystem) else ""

phys_disks = []
try:
    for dev in sorted(glob.glob("/sys/block/*")):
        dev_name = os.path.basename(dev)
        if not is_base_block_device(dev_name):
            continue
        sz = 0
        try:
            sz = int(open(dev + "/size").read().strip()) * 512
        except:
            continue
        if sz == 0:
            continue
        model = "Disk Drive"
        for mp in [dev + "/device/model", dev + "/device/name"]:
            if os.path.exists(mp):
                try:
                    m = open(mp).read().strip()
                    if m:
                        model = m
                        break
                except:
                    pass
        rot = None
        try:
            rot = open(dev + "/queue/rotational").read().strip()
        except:
            pass
        is_ssd = False if rot == "1" else (True if rot == "0" or dev_name.startswith("nvme") else None)
        parts = []
        for part in sorted(glob.glob(dev + "/*/partition")):
            p_dir = os.path.dirname(part)
            p_name = os.path.basename(p_dir)
            try:
                p_num = int(open(part).read().strip())
                p_sz = int(open(p_dir + "/size").read().strip()) * 512
                parts.append({"name": p_name, "partition_num": p_num, "size_bytes": p_sz})
            except:
                pass
        st = disk_rates.get(dev_name)
        r_rate = st[0] if st else None
        w_rate = st[1] if st else None
        phys_disks.append({
            "name": dev_name,
            "model": model,
            "bus_interface": disk_bus_interface(dev),
            "discard_supported": disk_discard_supported(dev),
            "smart_status": "",
            "total_bytes": sz,
            "is_ssd": is_ssd,
            "partition_count": len(parts),
            "partitions": parts,
            "read_rate": r_rate,
            "write_rate": w_rate
        })
except:
    pass

data = {
    "cpu_model": cpu_model,
    "cores": max(cores, 1),
    "cpu_usage": cpu_usage,
    "cpu_core_usages": cpu_core_usages,
    "cpu_freqs": cpu_freqs,
    "cpu_power_cap": cpu_power_cap,
    "cpu_power": cpu_power,
    "mem_total": mem.get("MemTotal", 0),
    "mem_avail": mem.get("MemAvailable", mem.get("MemFree", 0)),
    "mem_free": mem.get("MemFree"),
    "swap_total": mem.get("SwapTotal", 0),
    "swap_free": mem.get("SwapFree", 0),
    "disks": disks,
    "total_disk_read_rate": tot_disk_read_rate,
    "total_disk_write_rate": tot_disk_write_rate,
    "temps": temps,
    "fans": fans,
    "gpus": gpus,
    "networks": networks,
    "network_stats_available": n_stats_available,
    "network_rates_available": network_rates_available,
    "total_rx_rate": total_rx_rate,
    "total_tx_rate": total_tx_rate,
    "active_sockets": active_sockets,
    "power": {
        "ac_online": ac_online,
        "batteries": batteries,
        "charge_limit": charge_limit
    },
    "top_apps": top_apps,
    "process_count": process_count,
    "os_name": os_name,
    "os_version": os_version,
    "uptime": uptime,
    "socket_stats": socket_stats,
    "physical_disks": phys_disks
}
print(json.dumps(data))
"#)
    };
}
