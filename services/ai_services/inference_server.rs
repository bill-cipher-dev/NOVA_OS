pub const FEATURE_DIM: usize = 8;

static WEIGHTS_L1: [i8; 4 * FEATURE_DIM] = [
    24, 28, 16, 12,  8,  4,  0,  0,
     8, 12, 32, 24, 16,  8,  4,  0,
     4,  8, 12, 28, 32, 12,  8,  4,
    12, 16, 12, 16, 12, 32, 24, 20,
];
static BIAS_L1: [i32; 4] = [-48, -56, -40, -72];
static WEIGHTS_OUT: [i8; 4] = [28, 24, 24, 38];
static BIAS_OUT: i32 = -28;

pub struct InferenceRequest {
    pub pid: u64,
    pub features: [i8; FEATURE_DIM],
}

pub struct InferenceServer {
    pub inferences_served: u64,
}

impl InferenceServer {
    pub const fn new() -> Self {
        Self { inferences_served: 0 }
    }

    pub fn evaluate(&mut self, req: &InferenceRequest) -> u32 {
        let _pid = req.pid;
        self.inferences_served = self.inferences_served.saturating_add(1);
        let mut hidden = [0i32; 4];

        for h in 0..4 {
            let base = h * FEATURE_DIM;
            let mut acc = BIAS_L1[h];
            for i in 0..FEATURE_DIM {
                acc = acc.saturating_add((WEIGHTS_L1[base + i] as i32) * (req.features[i] as i32));
            }
            let scaled = acc / 16;
            hidden[h] = if scaled > 0 { scaled } else { 0 };
        }

        let mut out = BIAS_OUT;
        for h in 0..4 {
            out = out.saturating_add((hidden[h] * (WEIGHTS_OUT[h] as i32)) / 32);
        }

        if out <= 0 {
            0
        } else if out >= 100 {
            100
        } else {
            out as u32
        }
    }
}
