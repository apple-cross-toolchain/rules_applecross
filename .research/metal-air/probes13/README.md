# Probes of 2026-12-10, batch 13: thread in mangled names; aliasing across address spaces (Xcode 27.2, Metal Toolchain 27B47, the juicebox image)

Compiled with `metal -c -target air64-apple-ios17.0-simulator -ffast-math` in the juicebox container (Xcode's metal
called by path, SDKROOT set). Black-box: only the compiled output was read (its function names; its IR through our
llvm-dis), never the compiler.

## q33, q33b: explicit thread in mangled names

Xcode's names (noinline functions):

    n1(const device float*, thread float*)            _Z2n1PU9MTLdeviceKfPf
    n2(const device float*, thread float&)            _Z2n2PU9MTLdeviceKfRf
    t1<float>(const device T*, thread T*)             _Z2t1IfET_PU9MTLdeviceKS0_PS0_
    t2<float>(const device T*, thread float*)         _Z2t2IfET_PU9MTLdeviceKS0_Pf
    t3<float,float>(const device T*, thread U*)       _Z2t3IffET0_PU9MTLdeviceKT_PS0_
    t4<3>(const device float*, thread float*)         _Z2t4ILi3EEfPU9MTLdeviceKfPf
    t5<float>(const device T*, thread T&)             _Z2t5IfET_PU9MTLdeviceKS0_RS0_
    g5(thread const St&)                              _Z2g5RK2St
    g6(thread St*)                                    _Z2g6P2St
    g8<St>(thread const T&)                           _Z2g8I2StEfRKT_
    g9(thread float2&)                                _Z2g9RDv2_f
    g10(device const St&)                             _Z3g10RU9MTLdeviceK2St

An explicit thread is never mangled (no U9MTLthread), in templates or not; device is (U9MTLdevice). The corpus's
references have no U9MTLthread either. Ours (before the fix) made thread address space 9 in its names pass, so
added U9MTLthread and failed to instantiate t1/t3-like templates called with a local array.

## q34: a store into another space between two loads of one value

Loads left in each function by Xcode:

    a_thread   device load, thread store         1
    a_tg       device load, threadgroup store    1
    a_dev      device load, device store         2
    b_const    constant load, device store       1
    b_tg       threadgroup load, device store    1
    b_thread   thread load, device store         1
    c_tgthr    threadgroup load, thread store    1
    g_gen      device load, thread store (template, explicit spaces)   1

Ours before llvm-air-address-space-aa.patch: 2 in every one but b_const. So Xcode's alias analysis takes the
address spaces for disjoint memories; device against device may alias.
