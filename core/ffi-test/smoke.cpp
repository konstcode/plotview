// C++ smoke test of the C ABI: the header compiles as C++, and parse,
// geometry, errors, progress and cross-thread cancel work through it.
// Usage: plotview_ffi_smoke <samples-dir> <scratch-output-file>

#include "plotview_core.h"

#include <atomic>
#include <cstdio>
#include <fstream>
#include <iterator>
#include <string>
#include <thread>
#include <vector>

static int failures = 0;
#define CHECK(cond)                                                              \
    do {                                                                         \
        if (!(cond)) {                                                           \
            std::fprintf(stderr, "%s:%d: CHECK failed: %s\n", __FILE__, __LINE__, \
                         #cond);                                                 \
            ++failures;                                                          \
        }                                                                        \
    } while (0)

static std::vector<uint8_t> readFile(const std::string &path)
{
    std::ifstream f(path, std::ios::binary);
    return {std::istreambuf_iterator<char>(f), std::istreambuf_iterator<char>()};
}

static PvJob *parseFile(const std::string &path, PvParseError *err)
{
    const std::vector<uint8_t> bytes = readFile(path);
    PvJob *job = nullptr;
    pv_job_parse(bytes.data(), bytes.size(), &job, err);
    return job;
}

struct SendState {
    PvCancel *cancel;
    std::atomic<size_t> chunks{0};
    size_t total = 0;
};

static void onProgress(void *user, const PvProgress *p)
{
    auto *s = static_cast<SendState *>(user);
    s->total = p->chunks_total;
    s->chunks.store(p->chunks_sent);
}

int main(int argc, char **argv)
{
    if (argc != 3) {
        std::fprintf(stderr, "usage: %s <samples-dir> <output-file>\n", argv[0]);
        return 2;
    }
    const std::string samples = argv[1];
    const std::string out = argv[2];

    // Geometry crosses as borrowed arrays.
    PvParseError err;
    PvJob *job = parseFile(samples + "/two-shapes.plt", &err);
    CHECK(job != nullptr);
    CHECK(err.kind == PV_PARSE_ERROR_KIND_NONE);
    CHECK(pv_job_cut_count(job) == 2);
    size_t n = 0;
    uint8_t tool = 0;
    const PvPointMm *pts = pv_job_cut(job, 0, &n, &tool);
    CHECK(pts != nullptr && n == 4 && tool == 1);
    CHECK(pts[0].x == 10.0 && pts[0].y == 10.0);
    pv_job_travels(job, &n);
    CHECK(n == 3);
    PvBBox box;
    CHECK(pv_job_bbox(job, &box));
    CHECK(box.max_x - box.min_x == 115.0 && box.max_y - box.min_y == 50.0);
    pv_job_free(job);

    // Errors cross as a caller-owned struct.
    job = parseFile(samples + "/broken.plt", &err);
    CHECK(job == nullptr);
    CHECK(err.offset == 18);
    CHECK(err.kind == PV_PARSE_ERROR_KIND_ODD_COORDINATE_COUNT);
    CHECK(std::string(err.message) == "odd number of coordinates at byte 18");

    // Send big.plt on a worker thread; cancel from this thread mid-way.
    job = parseFile(samples + "/big.plt", &err);
    CHECK(job != nullptr);
    SendState state{pv_cancel_new()};
    PvStatus status = PV_STATUS_OK;
    char msg[256];
    std::thread worker([&] {
        status = pv_job_send_to_file(job, out.c_str(), 1, state.cancel, onProgress, &state,
                                     msg, sizeof msg);
    });
    while (state.chunks.load() < 5)
        std::this_thread::yield();
    pv_cancel_request(state.cancel);
    worker.join();
    pv_cancel_free(state.cancel);
    CHECK(status == PV_STATUS_CANCELLED);
    CHECK(state.chunks.load() < state.total);
    const std::vector<uint8_t> written = readFile(out);
    CHECK(written.size() > 3 && std::string(written.end() - 3, written.end()) == "PU;");
    pv_job_free(job);

    // I/O errors cross as text.
    job = parseFile(samples + "/square.plt", &err);
    status = pv_job_send_to_file(job, (out + ".missing-dir/x.plt").c_str(), 0, nullptr, nullptr,
                                 nullptr, msg, sizeof msg);
    CHECK(status == PV_STATUS_IO_ERROR);
    CHECK(std::string(msg).rfind("cannot create", 0) == 0);
    pv_job_free(job);

    std::printf("plotview core %s: %s\n", pv_version(), failures ? "FAILED" : "ok");
    return failures ? 1 : 0;
}
