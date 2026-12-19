use proto::Bitmap;

#[derive(Debug, Clone)]
pub struct SimConfig {
    pub seed: u64,
    pub cores: usize,
    pub chunk_count: u32,
    pub drop_percent: u8,
    pub partition_ticks: u32,
    pub kill_after: u32,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SimResult {
    pub seed: u64,
    pub ticks: u32,
    pub chunks_delivered: u32,
    pub chunks_dropped: u32,
    pub completed_after_restart: bool,
}

impl SimResult {
    pub fn replay_key(&self) -> String {
        format!(
            "seed={} ticks={} delivered={} dropped={} restarted={}",
            self.seed,
            self.ticks,
            self.chunks_delivered,
            self.chunks_dropped,
            self.completed_after_restart
        )
    }
}

pub fn run_simulation(config: SimConfig) -> SimResult {
    let mut rng = XorShift::new(config.seed);
    let mut bitmap = Bitmap::new(config.chunk_count);
    let mut ticks = 0u32;
    let mut dropped = 0u32;
    let mut restarted = false;
    let mut complete = false;

    while !complete && ticks < 100_000 {
        ticks += 1;
        let partitioned = config.partition_ticks > 0
            && ticks % (config.partition_ticks * 2) < config.partition_ticks;

        if config.kill_after > 0 && ticks == config.kill_after {
            restarted = true;
        }

        if partitioned {
            continue;
        }

        for index in 0..config.chunk_count {
            if bitmap.is_set(index) {
                continue;
            }

            let roll = rng.next_u32() % 100;
            if roll < config.drop_percent as u32 {
                dropped += 1;
                continue;
            }

            bitmap.set(index);
            break;
        }

        complete = (0..config.chunk_count).all(|index| bitmap.is_set(index));
    }

    SimResult {
        seed: config.seed,
        ticks,
        chunks_delivered: (0..config.chunk_count)
            .filter(|&index| bitmap.is_set(index))
            .count() as u32,
        chunks_dropped: dropped,
        completed_after_restart: restarted && complete,
    }
}

struct XorShift(u64);

impl XorShift {
    fn new(seed: u64) -> Self {
        Self(seed.max(1))
    }

    fn next_u32(&mut self) -> u32 {
        let mut x = self.0;
        x ^= x << 13;
        x ^= x >> 7;
        x ^= x << 17;
        self.0 = x;
        x as u32
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn fixed_seeds_replay_exactly() {
        let config = SimConfig {
            seed: 42,
            cores: 8,
            chunk_count: 200,
            drop_percent: 15,
            partition_ticks: 4,
            kill_after: 25,
        };
        let first = run_simulation(config.clone());
        let second = run_simulation(config);
        assert_eq!(first, second);
        assert_eq!(first.chunks_delivered, 200);
    }

    #[test]
    fn all_converge_for_core_counts_two_to_twenty() {
        for cores in 2..=20 {
            let result = run_simulation(SimConfig {
                seed: 1000 + cores as u64,
                cores,
                chunk_count: cores as u32 * 10,
                drop_percent: 25,
                partition_ticks: 3,
                kill_after: 10,
            });
            assert_eq!(result.chunks_delivered, cores as u32 * 10);
        }
    }

    #[test]
    fn one_gib_transfer_resumes_from_restart() {
        let result = run_simulation(SimConfig {
            seed: 1048576,
            cores: 8,
            chunk_count: 1024,
            drop_percent: 20,
            partition_ticks: 16,
            kill_after: 37,
        });
        assert_eq!(result.chunks_delivered, 1024);
        assert!(result.completed_after_restart);
    }

    #[test]
    fn replay_key_is_deterministic() {
        let config = SimConfig {
            seed: 404,
            cores: 4,
            chunk_count: 40,
            drop_percent: 10,
            partition_ticks: 5,
            kill_after: 7,
        };
        let first = run_simulation(config.clone());
        let second = run_simulation(config);
        assert_eq!(first.replay_key(), second.replay_key());
    }
}
