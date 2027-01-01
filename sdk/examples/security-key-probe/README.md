# Security key probe (TEST only)

One program with two roles for the kernel profile `test-security-key`: the key service
(`services/security-key`) on call 0x96, and a client in the place of sign-in. The client asks
three questions of each key and reports what it sees. `tools/run_security_key.py` runs it in a
virtual machine with a simulated key. No product, installer or trial image contains it.

The client gives the service its number (`SEED`) from the clock and the process number, which never
repeat in one run. A product must take random bytes from the entropy service.
