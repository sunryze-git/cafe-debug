// clang --target=powerpc-none-eabi -g -O2 -fdebug-compilation-dir=. -c symbolization_probe.c -o /tmp/symbolization_probe.o
// ld.lld -m elf32ppc -e symbolization_probe /tmp/symbolization_probe.o -o symbolization_probe.elf
void symbolization_probe(void)
{
    __asm__ volatile("nop");
    __asm__ volatile("nop");
}
