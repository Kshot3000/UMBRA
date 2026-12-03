// UMBRA U3 — fused negacyclic polynomial product on CUDA.
//
// One thread block computes one complete product in the ring
// Z_q[X]/(X^N + 1), q = 998244353, N in {1024, 2048, 4096}:
//   load (bit-reversal + psi twist fused) -> forward NTT (Cooley-Tukey)
//   -> pointwise multiply -> inverse NTT (Gentleman-Sande)
//   -> store (bit-reversal + N^-1 scale + psi^-1 untwist fused).
// The stage conventions mirror crates/umbra-core/src/ntt.rs exactly, so
// results are bit-for-bit identical to the CPU reference.
//
// Shared-memory layout: two u32 arrays of N entries, padded by one u32 per
// 32 (phys(i) = i + (i >> 5)) so butterfly strides that are multiples of
// the 32-bank count do not serialise on one bank, plus a per-stage
// twiddle table of at most N/2 entries. N = 4096 costs
// 2 * 4224 * 4 B + 2048 * 4 B = 41 KB, inside the 48 KB default limit.
//
// Twiddles (v2, per ARCHITECTURE_CRITIQUE §2): each stage's table
// wlen^0..wlen^(half-1) is built once per stage — threads compute one
// entry each by powmod in parallel — and butterflies then read the
// table. v1 computed powmod(wlen, j) inside every butterfly, which the
// first device run measured as the dominant kernel cost.
//
// Modular multiplication uses Barrett reduction (mu = floor(2^62 / q),
// valid for q < 2^30 and products < 2^60): the u64 `%` operator compiles
// to a long division sequence on sm_86 and was the other v1 cost.

#include <cstdint>
#include <cuda_runtime.h>

namespace {

constexpr uint32_t kThreads = 512;

// Barrett multiplier for one fixed modulus, set at kernel start.
__device__ uint64_t g_mu;
__device__ uint32_t g_q;

__device__ __forceinline__ uint32_t addmod(uint32_t a, uint32_t b) {
    uint32_t s = a + b;
    return s >= g_q ? s - g_q : s;
}

__device__ __forceinline__ uint32_t submod(uint32_t a, uint32_t b) {
    return a >= b ? a - b : a + (g_q - b);
}

__device__ __forceinline__ uint32_t mulmod(uint32_t a, uint32_t b) {
    uint64_t x = static_cast<uint64_t>(a) * b;  // < 2^60
    // (x * g_mu) >> 62 without a compiler-extension 128-bit type: MSVC
    // (nvcc host + device) has no __int128, so the 93-bit product
    // (x < 2^60, g_mu < 2^33) is assembled in 32-bit limbs.
    //   x  = xh*2^32 + xl,  mu = mh*2^32 + ml
    //   x*mu = p2*2^64 + mid*2^32 + low
    //   (x*mu) >> 62 = (p2 << 2) + (mid >> 30)
    const uint32_t xl = static_cast<uint32_t>(x);
    const uint32_t xh = static_cast<uint32_t>(x >> 32);
    const uint32_t ml = static_cast<uint32_t>(g_mu);
    const uint32_t mh = static_cast<uint32_t>(g_mu >> 32);
    const uint64_t p0 = static_cast<uint64_t>(xl) * ml;
    const uint64_t p1 = static_cast<uint64_t>(xl) * mh +
                        static_cast<uint64_t>(xh) * ml + (p0 >> 32);
    const uint64_t p2 = static_cast<uint64_t>(xh) * mh + (p1 >> 32);
    const uint64_t qhat = (p2 << 2) + ((p1 & 0xFFFFFFFFull) >> 30);
    uint64_t r = x - qhat * g_q;
    // qhat is within 2 of the true quotient.
    while (r >= g_q) r -= g_q;
    return static_cast<uint32_t>(r);
}

__device__ __forceinline__ uint32_t powmod(uint32_t base, uint32_t exp) {
    uint32_t r = 1;
    while (exp != 0) {
        if (exp & 1u) r = mulmod(r, base);
        base = mulmod(base, base);
        exp >>= 1u;
    }
    return r;
}

__device__ __forceinline__ uint32_t bitrev(uint32_t x, uint32_t bits) {
    uint32_t r = 0;
    for (uint32_t i = 0; i < bits; ++i) {
        r = (r << 1) | (x & 1u);
        x >>= 1u;
    }
    return r;
}

// Padded shared-memory index (one pad u32 per 32 entries).
__device__ __forceinline__ uint32_t phys(uint32_t i) { return i + (i >> 5); }

// Build this stage's twiddle table cooperatively: tw[j] = wlen^j.
__device__ void build_twiddles(uint32_t* tw, uint32_t half, uint32_t wlen) {
    for (uint32_t j = threadIdx.x; j < half; j += kThreads) {
        tw[j] = powmod(wlen, j);
    }
    __syncthreads();
}

__device__ void ntt_forward_shared(uint32_t* s, uint32_t* tw, uint32_t n, uint32_t omega) {
    const uint32_t tid = threadIdx.x;
    for (uint32_t len = 2; len <= n; len <<= 1) {
        const uint32_t half = len >> 1;
        build_twiddles(tw, half, powmod(omega, n / len));
        const uint32_t butterflies = n >> 1;
        for (uint32_t bf = tid; bf < butterflies; bf += kThreads) {
            const uint32_t chunk = bf / half;
            const uint32_t j = bf % half;
            const uint32_t x = chunk * len + j;
            const uint32_t y = x + half;
            const uint32_t u = s[phys(x)];
            const uint32_t v = mulmod(s[phys(y)], tw[j]);
            s[phys(x)] = addmod(u, v);
            s[phys(y)] = submod(u, v);
        }
        __syncthreads();
    }
}

__device__ void ntt_inverse_shared(uint32_t* s, uint32_t* tw, uint32_t n, uint32_t omega_inv) {
    const uint32_t tid = threadIdx.x;
    for (uint32_t len = n; len >= 2; len >>= 1) {
        const uint32_t half = len >> 1;
        build_twiddles(tw, half, powmod(omega_inv, n / len));
        const uint32_t butterflies = n >> 1;
        for (uint32_t bf = tid; bf < butterflies; bf += kThreads) {
            const uint32_t chunk = bf / half;
            const uint32_t j = bf % half;
            const uint32_t x = chunk * len + j;
            const uint32_t y = x + half;
            const uint32_t u = s[phys(x)];
            const uint32_t v = s[phys(y)];
            s[phys(x)] = addmod(u, v);
            s[phys(y)] = mulmod(submod(u, v), tw[j]);
        }
        __syncthreads();
        if (len == 2) break;  // last stage done; avoid one empty pass
    }
}

__device__ void fused_product(const uint32_t* __restrict__ a,
                              const uint32_t* __restrict__ b,
                              uint32_t* __restrict__ out,
                              uint32_t n, uint32_t q, uint64_t mu,
                              uint32_t omega, uint32_t omega_inv,
                              uint32_t psi, uint32_t psi_inv,
                              uint32_t n_inv) {
    // Two padded spectra + the per-stage twiddle table.
    // Sized for the maximum N = 4096 (+128 pad, table N/2).
    __shared__ uint32_t sa[4224];
    __shared__ uint32_t sb[4224];
    __shared__ uint32_t tw[2048];

    if (threadIdx.x == 0) {
        g_mu = mu;
        g_q = q;
    }
    __syncthreads();

    const uint32_t tid = threadIdx.x;
    const uint32_t bits = __ffs(n) - 1;  // log2(n) for power-of-two n

    // Load with fused bit-reversal and psi twist: shared[bitrev(i)] = in[i] * psi^i.
    for (uint32_t i = tid; i < n; i += kThreads) {
        const uint32_t t = powmod(psi, i);
        sa[phys(bitrev(i, bits))] = mulmod(a[i], t);
        sb[phys(bitrev(i, bits))] = mulmod(b[i], t);
    }
    __syncthreads();

    ntt_forward_shared(sa, tw, n, omega);
    ntt_forward_shared(sb, tw, n, omega);

    // Pointwise multiply in shared memory (result stays in sa).
    for (uint32_t i = tid; i < n; i += kThreads) {
        sa[phys(i)] = mulmod(sa[phys(i)], sb[phys(i)]);
    }
    __syncthreads();

    ntt_inverse_shared(sa, tw, n, omega_inv);

    // Store with fused bit-reversal, N^-1 scaling, and psi untwist:
    // shared index i holds the coefficient for natural index bitrev(i).
    for (uint32_t i = tid; i < n; i += kThreads) {
        const uint32_t j = bitrev(i, bits);
        uint32_t v = mulmod(sa[phys(i)], n_inv);
        v = mulmod(v, powmod(psi_inv, j));
        out[j] = v;
    }
}

__global__ void fused_negacyclic_mul_kernel(const uint32_t* __restrict__ a,
                                            const uint32_t* __restrict__ b,
                                            uint32_t* __restrict__ out,
                                            uint32_t n, uint32_t q, uint64_t mu,
                                            uint32_t omega, uint32_t omega_inv,
                                            uint32_t psi, uint32_t psi_inv,
                                            uint32_t n_inv) {
    fused_product(a, b, out, n, q, mu, omega, omega_inv, psi, psi_inv, n_inv);
}

// Batched variant: block p computes product p from flat batch buffers.
// This is the coprocessor shape — many independent products in flight
// across all SMs instead of one block on one SM.
__global__ void fused_negacyclic_mul_batch_kernel(const uint32_t* __restrict__ a,
                                                  const uint32_t* __restrict__ b,
                                                  uint32_t* __restrict__ out,
                                                  uint32_t n, uint32_t q, uint64_t mu,
                                                  uint32_t omega, uint32_t omega_inv,
                                                  uint32_t psi, uint32_t psi_inv,
                                                  uint32_t n_inv) {
    const size_t off = static_cast<size_t>(blockIdx.x) * n;
    fused_product(a + off, b + off, out + off, n, q, mu, omega, omega_inv,
                  psi, psi_inv, n_inv);
}

}  // namespace

extern "C" int umbra_cuda_device_count() {
    int count = 0;
    if (cudaGetDeviceCount(&count) != cudaSuccess) return -1;
    return count;
}

// Kernel-only timing: buffers are allocated and filled ONCE, then the
// fused kernel is launched `reps` times back-to-back; cudaEvents measure
// the launch loop. Returns microseconds per launch, or -1.0 on error.
// This separates the kernel's own cost from the per-call path
// (allocation + transfers + synchronisation) measured by
// umbra_cuda_poly_mul — the U3 evidence reports both, labelled.
extern "C" double umbra_cuda_kernel_only_us(const uint32_t* a, const uint32_t* b,
                                            uint32_t n, uint32_t q, uint64_t mu,
                                            uint32_t omega, uint32_t omega_inv,
                                            uint32_t psi, uint32_t psi_inv,
                                            uint32_t n_inv, int reps) {
    if (n != 1024 && n != 2048 && n != 4096) return -1.0;
    const size_t bytes = static_cast<size_t>(n) * sizeof(uint32_t);
    uint32_t *da = nullptr, *db = nullptr, *dout = nullptr;
    cudaEvent_t start = nullptr, stop = nullptr;
    double result = -1.0;
    if (cudaMalloc(&da, bytes) != cudaSuccess) goto done;
    if (cudaMalloc(&db, bytes) != cudaSuccess) goto done;
    if (cudaMalloc(&dout, bytes) != cudaSuccess) goto done;
    if (cudaMemcpy(da, a, bytes, cudaMemcpyHostToDevice) != cudaSuccess) goto done;
    if (cudaMemcpy(db, b, bytes, cudaMemcpyHostToDevice) != cudaSuccess) goto done;
    // One warm launch so module load / first-touch costs stay out.
    fused_negacyclic_mul_kernel<<<1, kThreads>>>(da, db, dout, n, q, mu, omega,
                                                 omega_inv, psi, psi_inv, n_inv);
    if (cudaDeviceSynchronize() != cudaSuccess) goto done;
    if (cudaEventCreate(&start) != cudaSuccess) goto done;
    if (cudaEventCreate(&stop) != cudaSuccess) goto done;
    if (cudaEventRecord(start) != cudaSuccess) goto done;
    for (int i = 0; i < reps; ++i) {
        fused_negacyclic_mul_kernel<<<1, kThreads>>>(da, db, dout, n, q, mu, omega,
                                                     omega_inv, psi, psi_inv, n_inv);
    }
    if (cudaEventRecord(stop) != cudaSuccess) goto done;
    if (cudaEventSynchronize(stop) != cudaSuccess) goto done;
    {
        float ms = 0.0f;
        if (cudaEventElapsedTime(&ms, start, stop) != cudaSuccess) goto done;
        result = static_cast<double>(ms) * 1000.0 / static_cast<double>(reps);
    }
done:
    if (start) cudaEventDestroy(start);
    if (stop) cudaEventDestroy(stop);
    if (da) cudaFree(da);
    if (db) cudaFree(db);
    if (dout) cudaFree(dout);
    return result;
}

// Returns 0 on success, nonzero on any CUDA error. All transfers for one
// product happen inside this call (v1: nothing stays resident between
// calls — reported as a finding in the U3 evidence, not hidden).
extern "C" int umbra_cuda_poly_mul(const uint32_t* a, const uint32_t* b,
                                   uint32_t* out, uint32_t n, uint32_t q,
                                   uint64_t mu,
                                   uint32_t omega, uint32_t omega_inv,
                                   uint32_t psi, uint32_t psi_inv,
                                   uint32_t n_inv) {
    if (n != 1024 && n != 2048 && n != 4096) return 2;
    const size_t bytes = static_cast<size_t>(n) * sizeof(uint32_t);
    uint32_t *da = nullptr, *db = nullptr, *dout = nullptr;
    int rc = 1;
    if (cudaMalloc(&da, bytes) != cudaSuccess) goto done;
    if (cudaMalloc(&db, bytes) != cudaSuccess) goto done;
    if (cudaMalloc(&dout, bytes) != cudaSuccess) goto done;
    if (cudaMemcpy(da, a, bytes, cudaMemcpyHostToDevice) != cudaSuccess) goto done;
    if (cudaMemcpy(db, b, bytes, cudaMemcpyHostToDevice) != cudaSuccess) goto done;
    fused_negacyclic_mul_kernel<<<1, kThreads>>>(da, db, dout, n, q, mu, omega,
                                                 omega_inv, psi, psi_inv, n_inv);
    if (cudaGetLastError() != cudaSuccess) goto done;
    if (cudaDeviceSynchronize() != cudaSuccess) goto done;
    if (cudaMemcpy(out, dout, bytes, cudaMemcpyDeviceToHost) != cudaSuccess) goto done;
    rc = 0;
done:
    if (da) cudaFree(da);
    if (db) cudaFree(db);
    if (dout) cudaFree(dout);
    return rc;
}

// Batched product: `batch` independent products from flat buffers (each
// product n coefficients). One block per product — the coprocessor
// shape: many products in flight across all SMs instead of one block
// on one SM. Returns 0 on success, nonzero on any CUDA error.
extern "C" int umbra_cuda_poly_mul_batch(const uint32_t* a, const uint32_t* b,
                                         uint32_t* out, uint32_t batch,
                                         uint32_t n, uint32_t q, uint64_t mu,
                                         uint32_t omega, uint32_t omega_inv,
                                         uint32_t psi, uint32_t psi_inv,
                                         uint32_t n_inv) {
    if (n != 1024 && n != 2048 && n != 4096) return 2;
    if (batch == 0 || batch > 65535) return 2;
    const size_t bytes = static_cast<size_t>(batch) * n * sizeof(uint32_t);
    uint32_t *da = nullptr, *db = nullptr, *dout = nullptr;
    int rc = 1;
    if (cudaMalloc(&da, bytes) != cudaSuccess) goto done;
    if (cudaMalloc(&db, bytes) != cudaSuccess) goto done;
    if (cudaMalloc(&dout, bytes) != cudaSuccess) goto done;
    if (cudaMemcpy(da, a, bytes, cudaMemcpyHostToDevice) != cudaSuccess) goto done;
    if (cudaMemcpy(db, b, bytes, cudaMemcpyHostToDevice) != cudaSuccess) goto done;
    fused_negacyclic_mul_batch_kernel<<<batch, kThreads>>>(da, db, dout, n, q, mu,
                                                           omega, omega_inv, psi,
                                                           psi_inv, n_inv);
    if (cudaGetLastError() != cudaSuccess) goto done;
    if (cudaDeviceSynchronize() != cudaSuccess) goto done;
    if (cudaMemcpy(out, dout, bytes, cudaMemcpyDeviceToHost) != cudaSuccess) goto done;
    rc = 0;
done:
    if (da) cudaFree(da);
    if (db) cudaFree(db);
    if (dout) cudaFree(dout);
    return rc;
}

// Batched kernel-only timing: buffers allocated and filled ONCE, then
// the batch grid is launched `reps` times back-to-back. Returns
// microseconds PER PRODUCT, or -1.0 on error. This is the throughput
// counterpart of umbra_cuda_kernel_only_us.
extern "C" double umbra_cuda_batch_us(const uint32_t* a, const uint32_t* b,
                                      uint32_t batch, uint32_t n, uint32_t q,
                                      uint64_t mu, uint32_t omega,
                                      uint32_t omega_inv, uint32_t psi,
                                      uint32_t psi_inv, uint32_t n_inv,
                                      int reps) {
    if (n != 1024 && n != 2048 && n != 4096) return -1.0;
    if (batch == 0 || batch > 65535 || reps < 1) return -1.0;
    const size_t bytes = static_cast<size_t>(batch) * n * sizeof(uint32_t);
    uint32_t *da = nullptr, *db = nullptr, *dout = nullptr;
    cudaEvent_t start = nullptr, stop = nullptr;
    double result = -1.0;
    if (cudaMalloc(&da, bytes) != cudaSuccess) goto done;
    if (cudaMalloc(&db, bytes) != cudaSuccess) goto done;
    if (cudaMalloc(&dout, bytes) != cudaSuccess) goto done;
    if (cudaMemcpy(da, a, bytes, cudaMemcpyHostToDevice) != cudaSuccess) goto done;
    if (cudaMemcpy(db, b, bytes, cudaMemcpyHostToDevice) != cudaSuccess) goto done;
    fused_negacyclic_mul_batch_kernel<<<batch, kThreads>>>(da, db, dout, n, q, mu,
                                                           omega, omega_inv, psi,
                                                           psi_inv, n_inv);
    if (cudaDeviceSynchronize() != cudaSuccess) goto done;
    if (cudaEventCreate(&start) != cudaSuccess) goto done;
    if (cudaEventCreate(&stop) != cudaSuccess) goto done;
    if (cudaEventRecord(start) != cudaSuccess) goto done;
    for (int i = 0; i < reps; ++i) {
        fused_negacyclic_mul_batch_kernel<<<batch, kThreads>>>(da, db, dout, n, q, mu,
                                                               omega, omega_inv, psi,
                                                               psi_inv, n_inv);
    }
    if (cudaEventRecord(stop) != cudaSuccess) goto done;
    if (cudaEventSynchronize(stop) != cudaSuccess) goto done;
    {
        float ms = 0.0f;
        if (cudaEventElapsedTime(&ms, start, stop) != cudaSuccess) goto done;
        result = static_cast<double>(ms) * 1000.0 /
                 (static_cast<double>(reps) * static_cast<double>(batch));
    }
done:
    if (start) cudaEventDestroy(start);
    if (stop) cudaEventDestroy(stop);
    if (da) cudaFree(da);
    if (db) cudaFree(db);
    if (dout) cudaFree(dout);
    return result;
}

// ---------------------------------------------------------------------------
// U4R — resident external-product workspace.
//
// The per-call and batched paths above allocate three device buffers and
// upload BOTH product operands on every call. For an external product the
// second operand is key material: in the batched shape the same RGSW rows
// are re-uploaded for every ciphertext, and in a blind rotation the whole
// bootstrapping key (1024 RGSWs at the prototype dimensions) would be
// re-uploaded product by product. This workspace instead allocates its
// buffers ONCE, uploads the key material ONCE at create time, and per
// external product moves only the gadget-digit polynomials host->device
// (2*levels polys) and the product polynomials device->host
// (4*levels polys). Allocation count and cumulative H2D/D2H bytes are
// tracked in the handle so the traffic accounting in the evidence is
// read from the code's actual transfers, not asserted.
//
// Key layout (flat, per RGSW, in external-product pair order):
//   for each gadget level j: [ w_j.a, w_j.b, z_j.a, z_j.b ]
// Digit layout (flat, per external product):
//   [ b_digits[0..levels], a_digits[0..levels] ]
// Product p = 4*j + r multiplies digit (r < 2 ? b_digits[j] :
// a_digits[j]) by key poly (4*j + r) of RGSW `rgsw_index`.

namespace {

struct ResidentEp {
    uint32_t* d_key = nullptr;
    uint32_t* d_digits = nullptr;
    uint32_t* d_out = nullptr;
    uint32_t key_polys = 0;
    uint32_t digit_polys = 0;
    uint32_t out_polys = 0;
    uint32_t levels = 0;
    uint32_t n = 0;
    uint32_t q = 0;
    uint64_t mu = 0;
    uint32_t omega = 0, omega_inv = 0, psi = 0, psi_inv = 0, n_inv = 0;
    uint64_t h2d_bytes = 0;
    uint64_t d2h_bytes = 0;
    int allocations = 0;
};

__global__ void fused_ep_resident_kernel(const uint32_t* __restrict__ digits,
                                         const uint32_t* __restrict__ key,
                                         uint32_t* __restrict__ out,
                                         uint32_t rgsw_index, uint32_t levels,
                                         uint32_t n, uint32_t q, uint64_t mu,
                                         uint32_t omega, uint32_t omega_inv,
                                         uint32_t psi, uint32_t psi_inv,
                                         uint32_t n_inv) {
    const uint32_t p = blockIdx.x;
    const uint32_t j = p >> 2;
    const uint32_t r = p & 3u;
    const uint32_t digit_idx = (r < 2u) ? j : levels + j;
    const size_t key_idx = (static_cast<size_t>(rgsw_index) * 4u * levels) +
                           static_cast<size_t>(4u * j + r);
    fused_product(digits + static_cast<size_t>(digit_idx) * n,
                  key + key_idx * n, out + static_cast<size_t>(p) * n, n, q,
                  mu, omega, omega_inv, psi, psi_inv, n_inv);
}

}  // namespace

extern "C" void* umbra_cuda_resident_ep_create(
    const uint32_t* key, uint32_t key_polys, uint32_t digit_polys,
    uint32_t out_polys, uint32_t levels, uint32_t n, uint32_t q, uint64_t mu,
    uint32_t omega, uint32_t omega_inv, uint32_t psi, uint32_t psi_inv,
    uint32_t n_inv) {
    if (n != 1024 && n != 2048 && n != 4096) return nullptr;
    if (key_polys == 0 || digit_polys == 0 || out_polys == 0) return nullptr;
    auto* h = new ResidentEp();
    h->key_polys = key_polys;
    h->digit_polys = digit_polys;
    h->out_polys = out_polys;
    h->levels = levels;
    h->n = n;
    h->q = q;
    h->mu = mu;
    h->omega = omega;
    h->omega_inv = omega_inv;
    h->psi = psi;
    h->psi_inv = psi_inv;
    h->n_inv = n_inv;
    const size_t key_bytes = static_cast<size_t>(key_polys) * n * sizeof(uint32_t);
    const size_t digit_bytes = static_cast<size_t>(digit_polys) * n * sizeof(uint32_t);
    const size_t out_bytes = static_cast<size_t>(out_polys) * n * sizeof(uint32_t);
    if (cudaMalloc(&h->d_key, key_bytes) != cudaSuccess) goto fail;
    h->allocations++;
    if (cudaMalloc(&h->d_digits, digit_bytes) != cudaSuccess) goto fail;
    h->allocations++;
    if (cudaMalloc(&h->d_out, out_bytes) != cudaSuccess) goto fail;
    h->allocations++;
    if (cudaMemcpy(h->d_key, key, key_bytes, cudaMemcpyHostToDevice) != cudaSuccess) goto fail;
    h->h2d_bytes += key_bytes;
    return h;
fail:
    if (h->d_key) cudaFree(h->d_key);
    if (h->d_digits) cudaFree(h->d_digits);
    if (h->d_out) cudaFree(h->d_out);
    delete h;
    return nullptr;
}

extern "C" int umbra_cuda_resident_ep_run(void* handle, uint32_t rgsw_index,
                                          const uint32_t* digits,
                                          uint32_t* out) {
    auto* h = static_cast<ResidentEp*>(handle);
    if (h == nullptr) return 1;
    if (static_cast<uint64_t>(rgsw_index) * 4u * h->levels >= h->key_polys) return 2;
    const size_t digit_bytes = static_cast<size_t>(h->digit_polys) * h->n * sizeof(uint32_t);
    const size_t out_bytes = static_cast<size_t>(h->out_polys) * h->n * sizeof(uint32_t);
    if (cudaMemcpy(h->d_digits, digits, digit_bytes, cudaMemcpyHostToDevice) != cudaSuccess) return 1;
    h->h2d_bytes += digit_bytes;
    fused_ep_resident_kernel<<<h->out_polys, kThreads>>>(
        h->d_digits, h->d_key, h->d_out, rgsw_index, h->levels, h->n, h->q,
        h->mu, h->omega, h->omega_inv, h->psi, h->psi_inv, h->n_inv);
    if (cudaGetLastError() != cudaSuccess) return 1;
    if (cudaDeviceSynchronize() != cudaSuccess) return 1;
    if (cudaMemcpy(out, h->d_out, out_bytes, cudaMemcpyDeviceToHost) != cudaSuccess) return 1;
    h->d2h_bytes += out_bytes;
    return 0;
}

extern "C" uint64_t umbra_cuda_resident_ep_h2d_bytes(void* handle) {
    auto* h = static_cast<ResidentEp*>(handle);
    return h ? h->h2d_bytes : 0;
}

extern "C" uint64_t umbra_cuda_resident_ep_d2h_bytes(void* handle) {
    auto* h = static_cast<ResidentEp*>(handle);
    return h ? h->d2h_bytes : 0;
}

extern "C" int umbra_cuda_resident_ep_allocations(void* handle) {
    auto* h = static_cast<ResidentEp*>(handle);
    return h ? h->allocations : -1;
}

extern "C" void umbra_cuda_resident_ep_destroy(void* handle) {
    auto* h = static_cast<ResidentEp*>(handle);
    if (h == nullptr) return;
    if (h->d_key) cudaFree(h->d_key);
    if (h->d_digits) cudaFree(h->d_digits);
    if (h->d_out) cudaFree(h->d_out);
    delete h;
}
