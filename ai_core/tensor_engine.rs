pub const FEATURE_DIM: usize = 8;
pub const HIDDEN_DIM: usize = 4;

static LAYER1_WEIGHTS: [i8; HIDDEN_DIM * FEATURE_DIM] = [
    25,  30,  15,  10,   5,   5,   0,   0,
     5,  10,  35,  25,  15,   5,   5,   0,
     0,   5,  10,  30,  35,  10,   5,   5,
    10,  15,  10,  15,  10,  30,  25,  20,
];

static LAYER1_BIAS: [i32; HIDDEN_DIM] = [-50, -60, -40, -80];
static OUTPUT_WEIGHTS: [i8; HIDDEN_DIM] = [30, 25, 25, 40];
static OUTPUT_BIAS: i32 = -30;

pub struct TensorEngine;

impl TensorEngine {
    pub fn dot_product_i8(a: &[i8], b: &[i8]) -> i32 {
        let mut sum: i32 = 0;
        let len = core::cmp::min(a.len(), b.len());
        for i in 0..len {
            sum += (a[i] as i32) * (b[i] as i32);
        }
        sum
    }

    pub fn relu(val: i32) -> i32 {
        if val > 0 { val } else { 0 }
    }

    pub fn infer_risk_score(features: &[i8; FEATURE_DIM]) -> u32 {
        let mut hidden = [0i32; HIDDEN_DIM];

        for h in 0..HIDDEN_DIM {
            let row_offset = h * FEATURE_DIM;
            let row_weights = &LAYER1_WEIGHTS[row_offset..row_offset + FEATURE_DIM];
            let acc = Self::dot_product_i8(row_weights, features) + LAYER1_BIAS[h];
            hidden[h] = Self::relu(acc / 16);
        }

        let mut final_acc = OUTPUT_BIAS;
        for h in 0..HIDDEN_DIM {
            final_acc += (hidden[h] * (OUTPUT_WEIGHTS[h] as i32)) / 32;
        }

        if final_acc <= 0 {
            0
        } else if final_acc >= 100 {
            100
        } else {
            final_acc as u32
        }
    }
}
