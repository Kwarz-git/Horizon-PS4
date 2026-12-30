/* Declarations the SDK's headers lack, for the C code of dependencies. The shim defines them. */
#pragma once
#ifndef __ASSEMBLER__
#include <stddef.h>
#ifdef __cplusplus
extern "C" {
#endif
void arc4random_buf(void *buffer, size_t length);
#ifdef __cplusplus
}
#endif
#endif
