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
// the 32-bank count do not serialise on one bank. N = 4096 costs
// 2 * 4224 * 4 B = 33 KB, inside the 48 KB default shared limit.
//
// Twiddles: per-stage root wlen is derived from the stage root omega by
// exponentiation, and each butterfly's w = wlen^j is computed by powmod in
// the thread (<= 11 modular multiplies). Zero twiddle traffic; a shared
// per-stage twiddle table is the noted future optimisation.

#include <cstdint>
#include <cuda_runtime.h>

namespace {

constexpr uint32_t kThreads = 512;

__device__ __forceinline__ uint32_t addmod(uint32_t a, uint32_t b, uint32_t q) {
    uint32_t s = a + b;
    return s >= q ? s - q : s;
}

__device__ __forceinline__ uint32_t submod(uint32_t a, uint32_t b, uint32_t q) {
    return a >= b ? a - b : a + (q - b);
}

__device__ __forceinline__ uint32_t mulmod(uint32_t a, uint32_t b, uint32_t q) {
    return static_cast<uint32_t>((static_cast<uint64_t>(a) * b) % q);
}

__device__ __forceinline__ uint32_t powmod(uint32_t base, uint32_t exp, uint32_t q) {
    uint32_t r = 1;
    while (exp != 0) {
        if (exp & 1u) r = mulmod(r, base, q);
        base = mulmod(base, base, q);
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

__device__ void ntt_forward_shared(uint32_t* s, uint32_t n, uint32_t q, uint32_t omega) {
    const uint32_t tid = threadIdx.x;
    for (uint32_t len = 2; len <= n; len <<= 1) {
        const uint32_t half = len >> 1;
        const uint32_t wlen = powmod(omega, n / len, q);
        const uint32_t butterflies = n >> 1;
        for (uint32_t bf = tid; bf < butterflies; bf += kThreads) {
            const uint32_t chunk = bf / half;
            const uint32_t j = bf % half;
            const uint32_t x = chunk * len + j;
            const uint32_t y = x + half;
            const uint32_t w = powmod(wlen, j, q);
            const uint32_t u = s[phys(x)];
            const uint32_t v = mulmod(s[phys(y)], w, q);
            s[phys(x)] = addmod(u, v, q);
            s[phys(y)] = submod(u, v, q);
        }
        __syncthreads();
    }
}

__device__ void ntt_inverse_shared(uint32_t* s, uint32_t n, uint32_t q, uint32_t omega_inv) {
    const uint32_t tid = threadIdx.x;
    for (uint32_t len = n; len >= 2; len >>= 1) {
        const uint32_t half = len >> 1;
        const uint32_t wlen = powmod(omega_inv, n / len, q);
        const uint32_t butterflies = n >> 1;
        for (uint32_t bf = tid; bf < butterflies; bf += kThreads) {
            const uint32_t chunk = bf / half;
            const uint32_t j = bf % half;
            const uint32_t x = chunk * len + j;
            const uint32_t y = x + half;
            const uint32_t w = powmod(wlen, j, q);
            const uint32_t u = s[phys(x)];
            const uint32_t v = s[phys(y)];
            s[phys(x)] = addmod(u, v, q);
            s[phys(y)] = mulmod(submod(u, v, q), w, q);
        }
        __syncthreads();
        if (len == 2) break;  // avoid len >>= 1 underflow past the last stage
    }
}

__global__ void fused_negacyclic_mul_kernel(const uint32_t* __restrict__ a,
                                            const uint32_t* __restrict__ b,
                                            uint32_t* __restrict__ out,
                                            uint32_t n, uint32_t q,
                                            uint32_t omega, uint32_t omega_inv,
                                            uint32_t psi, uint32_t psi_inv,
                                            uint32_t n_inv) {
    // Two padded spectra. Sized for the maximum N = 4096 (+128 pad).
    __shared__ uint32_t sa[4224];
    __shared__ uint32_t sb[4224];

    const uint32_t tid = threadIdx.x;
    const uint32_t bits = __ffs(n) - 1;  // log2(n) for power-of-two n

    // Load with fused bit-reversal and psi twist: shared[bitrev(i)] = in[i] * psi^i.
    for (uint32_t i = tid; i < n; i += kThreads) {
        const uint32_t tw = powmod(psi, i, q);
        sa[phys(bitrev(i, bits))] = mulmod(a[i], tw, q);
        sb[phys(bitrev(i, bits))] = mulmod(b[i], tw, q);
    }
    __syncthreads();

    ntt_forward_shared(sa, n, q, omega);
    ntt_forward_shared(sb, n, q, omega);

    // Pointwise multiply in shared memory (result stays in sa).
    for (uint32_t i = tid; i < n; i += kThreads) {
        sa[phys(i)] = mulmod(sa[phys(i)], sb[phys(i)], q);
    }
    __syncthreads();

    ntt_inverse_shared(sa, n, q, omega_inv);

    // Store with fused bit-reversal, N^-1 scaling, and psi untwist:
    // shared index i holds the coefficient for natural index bitrev(i).
    for (uint32_t i = tid; i < n; i += kThreads) {
        const uint32_t j = bitrev(i, bits);
        uint32_t v = mulmod(sa[phys(i)], n_inv, q);
        v = mulmod(v, powmod(psi_inv, j, q), q);
        out[j] = v;
    }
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
                                            uint32_t n, uint32_t q,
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
    fused_negacyclic_mul_kernel<<<1, kThreads>>>(da, db, dout, n, q, omega,
                                                 omega_inv, psi, psi_inv, n_inv);
    if (cudaDeviceSynchronize() != cudaSuccess) goto done;
    if (cudaEventCreate(&start) != cudaSuccess) goto done;
    if (cudaEventCreate(&stop) != cudaSuccess) goto done;
    if (cudaEventRecord(start) != cudaSuccess) goto done;
    for (int i = 0; i < reps; ++i) {
        fused_negacyclic_mul_kernel<<<1, kThreads>>>(da, db, dout, n, q, omega,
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
    fused_negacyclic_mul_kernel<<<1, kThreads>>>(da, db, dout, n, q, omega,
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
