# Writes INPUT as a C array named NAME into OUTPUT
file(READ "${INPUT}" bytes HEX)
string(REGEX REPLACE "([0-9a-f][0-9a-f])" "0x\\1, " bytes "${bytes}")
file(WRITE "${OUTPUT}" "static const unsigned char ${NAME}[] __attribute__ ((aligned (64))) = { ${bytes}};\n")
