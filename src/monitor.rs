use std::{collections::BTreeMap, time::Instant};

pub const COMMAND: &str = r#"export LC_ALL=C
awk 'NR == 1 && $1 == "cpu" {print "cpu", $2, $3, $4, $5, $6, $7, $8, $9}' /proc/stat
awk '/^MemTotal:/ {total=$2} /^MemAvailable:/ {available=$2} END {print "mem", total, available}' /proc/meminfo
df -Pk / | awk 'END {print "disk", $2, $3}'
awk '{print "uptime", $1}' /proc/uptime
awk -F: 'NR > 2 && $1 !~ /^ *lo *$/ {split($2,a," "); print "net", $1, a[1], a[9]}' /proc/net/dev
printf 'kernel %s\n' "$(uname -sr)"
ps -eo pid=,pcpu=,pmem=,comm= --sort=-pcpu | head -n 12 | sed 's/^/proc /'
"#;

#[derive(Default)]
pub struct Snapshot {
    pub cpu_total: u64,
    pub cpu_idle: u64,
    pub memory_total: u64,
    pub memory_available: u64,
    pub disk_total: u64,
    pub disk_used: u64,
    pub uptime: u64,
    pub network: BTreeMap<String, (u64, u64)>,
    pub kernel: String,
    pub processes: Vec<Process>,
}

pub struct Process {
    pub pid: String,
    pub cpu: String,
    pub memory: String,
    pub name: String,
}

impl Snapshot {
    pub fn parse(text: &str) -> Result<Self, &'static str> {
        let mut sample = Self::default();
        for line in text.lines() {
            let Some((kind, content)) = line.split_once(' ') else {
                continue;
            };
            let fields: Vec<_> = content.split_whitespace().collect();
            match (kind, fields.as_slice()) {
                ("cpu", [user, nice, system, idle, wait, irq, soft, steal]) => {
                    let mut counts = [0u64; 8];
                    for (entry, text) in counts
                        .iter_mut()
                        .zip([user, nice, system, idle, wait, irq, soft, steal])
                    {
                        *entry = number(text)?;
                    }
                    sample.cpu_idle = counts[3].saturating_add(counts[4]);
                    sample.cpu_total = counts.into_iter().fold(0, u64::saturating_add);
                }
                ("mem", [total, available]) => {
                    sample.memory_total = number(total)?.saturating_mul(1024);
                    sample.memory_available = number(available)?.saturating_mul(1024);
                }
                ("disk", [total, used]) => {
                    sample.disk_total = number(total)?.saturating_mul(1024);
                    sample.disk_used = number(used)?.saturating_mul(1024);
                }
                ("uptime", [s]) => sample.uptime = number(s.split('.').next().unwrap_or(s))?,
                ("net", [name, receive, send]) => {
                    sample
                        .network
                        .insert((*name).to_owned(), (number(receive)?, number(send)?));
                }
                ("kernel", _) => sample.kernel = content.to_owned(),
                ("proc", [pid, cpu, memory, name @ ..]) => sample.processes.push(Process {
                    pid: (*pid).to_owned(),
                    cpu: (*cpu).to_owned(),
                    memory: (*memory).to_owned(),
                    name: name.join(" "),
                }),
                _ => {}
            }
        }
        if sample.cpu_total == 0 || sample.memory_total == 0 || sample.disk_total == 0 {
            return Err("Linux did not return CPU, memory, and root filesystem metrics");
        }
        Ok(sample)
    }
}

fn number(text: &str) -> Result<u64, &'static str> {
    text.parse().map_err(|_| "Linux returned an invalid metric")
}

pub struct Metrics {
    pub current: Snapshot,
    pub time: Instant,
    pub cpu: Option<f64>,
    pub receive: Option<f64>,
    pub transmit: Option<f64>,
}

impl Metrics {
    pub fn new(current: Snapshot, time: Instant, previous: Option<&Self>) -> Self {
        let cpu = previous.and_then(|previous| {
            let elapsed = current.cpu_total.checked_sub(previous.current.cpu_total)?;
            let idle = current.cpu_idle.checked_sub(previous.current.cpu_idle)?;
            (elapsed > 0 && idle <= elapsed).then(|| (elapsed - idle) as f64 / elapsed as f64)
        });
        let network = previous.and_then(|previous| {
            let seconds = time.checked_duration_since(previous.time)?.as_secs_f64();
            if seconds == 0.0
                || current.network.is_empty()
                || current.network.len() != previous.current.network.len()
            {
                return None;
            }
            let mut receive = 0.0;
            let mut transmit = 0.0;
            for (name, (current_rx, current_tx)) in &current.network {
                let (old_rx, old_tx) = previous.current.network.get(name)?;
                receive += current_rx.checked_sub(*old_rx)? as f64;
                transmit += current_tx.checked_sub(*old_tx)? as f64;
            }
            Some((receive / seconds, transmit / seconds))
        });
        Self {
            current,
            time,
            cpu,
            receive: network.map(|n| n.0),
            transmit: network.map(|n| n.1),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::time::Duration;

    fn sample(cpu: u64, idle: u64, rx: u64, tx: u64) -> Snapshot {
        Snapshot::parse(&format!(
            "cpu {cpu} 0 0 {idle} 0 0 0 0\nmem 2000 1500\ndisk 8000 1000\nuptime 123.75\nnet eth0 {rx} {tx}\nproc 42 30.1 0.9 process name\n",
        )).unwrap()
    }

    #[test]
    fn calculates_rates_from_counters() {
        let time = Instant::now();
        let first = Metrics::new(sample(100, 900, 200, 300), time, None);
        let next = Metrics::new(
            sample(125, 975, 300, 700),
            time + Duration::from_secs(2),
            Some(&first),
        );
        assert_eq!(next.cpu, Some(0.25));
        assert_eq!(next.receive, Some(50.0));
        assert_eq!(next.transmit, Some(200.0));
        assert_eq!(next.current.memory_total, 2_048_000);
        assert_eq!(next.current.processes[0].name, "process name");
        assert_eq!(next.current.uptime, 123);
    }

    #[test]
    fn rejects_incomplete_samples_and_ignores_counter_resets() {
        assert!(Snapshot::parse("mem 2000 1500").is_err());
        let time = Instant::now();
        let first = Metrics::new(sample(100, 900, 200, 300), time, None);
        let second = Metrics::new(
            sample(1, 9, 2, 3),
            time + Duration::from_secs(1),
            Some(&first),
        );
        assert_eq!(second.cpu, None);
        assert_eq!(second.receive, None);
    }
}
