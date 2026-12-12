// IOKit class for UniSMC. IOKit finds drivers through C++ classes, so this layer cannot be Rust;
// it only forwards to src/lib.rs.
#include <IOKit/IOService.h>
#include <mach/kmod.h>

extern "C" bool unismc_start();

class UniSMC : public IOService {
    OSDeclareDefaultStructors(UniSMC)
public:
    bool start(IOService *provider) override {
        if (!IOService::start(provider)) return false;
        if (!unismc_start()) { stop(provider); return false; }
        registerService();
        return true;
    }
};
OSDefineMetaClassAndStructors(UniSMC, IOService)

// Normally libkmod.a provides these; current Xcode does not ship it. C++ constructors are run by
// the kernel itself (XNU libkern/c++/OSRuntime.cpp), so start and stop have nothing to do.
extern "C" {
static kern_return_t unismc_kmod_start(kmod_info_t *, void *) { return KERN_SUCCESS; }
static kern_return_t unismc_kmod_stop(kmod_info_t *, void *) { return KERN_SUCCESS; }
__attribute__((visibility("default"))) KMOD_EXPLICIT_DECL(org.unimac.UniSMC, "0.0.0", unismc_kmod_start, unismc_kmod_stop)
}
