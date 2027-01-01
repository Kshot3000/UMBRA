// The helper's multi-scalar multiplication on an NVIDIA card: sppark's
// Pippenger (Apache-2.0) over BLS12-381 G1, with the public points kept in
// video memory between calls.
#include <cstring>
#include <exception>

#include <cuda.h>

#include <ff/bls12-381.hpp>
#include <ec/jacobian_t.hpp>
#include <ec/xyzz_t.hpp>

typedef jacobian_t<fp_t> point_t;
typedef xyzz_t<fp_t> bucket_t;
typedef bucket_t::affine_t affine_t;
typedef fr_t scalar_t;

#include <msm/pippenger.cuh>

#ifndef __CUDA_ARCH__

typedef msm_t<bucket_t, point_t, affine_t, scalar_t> veil_msm_t;

static_assert(sizeof(affine_t) == 96, "x and y, 6 limbs each");
static_assert(sizeof(scalar_t) == 32, "4 limbs");

// Returns null on failure. The object lives as long as the process.
extern "C" void* umbra_veil_points(const void* points, size_t n) noexcept {
    try {
        auto* m = new veil_msm_t(static_cast<const affine_t*>(points), n, sizeof(affine_t), 0);
        // The copy must be over before the caller frees its buffer.
        select_gpu(0).sync();
        return m;
    } catch (...) {
        return nullptr;
    }
}

// Scalars and the result are in Montgomery form. Writes x and y, or zeros for
// the point at infinity. Returns 0 on success.
extern "C" int umbra_veil_msm(void* points, void* out, const void* scalars, size_t n) noexcept {
    try {
        select_gpu(0);
        point_t sum;
        RustError status = static_cast<veil_msm_t*>(points)->invoke(
            sum, static_cast<const affine_t*>(nullptr), n,
            static_cast<const scalar_t*>(scalars), true);
        if (status.code != 0)
            return status.code;
        std::memset(out, 0, sizeof(affine_t));
        if (!sum.is_inf()) {
            affine_t a = sum;
            std::memcpy(out, &a, sizeof(a));
        }
        return 0;
    } catch (const std::exception&) {
        return -1;
    } catch (...) {
        return -2;
    }
}

#endif
