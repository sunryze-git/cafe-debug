#ifndef CAFE_DEBUG_INSTALLER_FILE_TRANSACTION_H
#define CAFE_DEBUG_INSTALLER_FILE_TRANSACTION_H

#include <stddef.h>
#include <stdint.h>
#include <stdio.h>
#include <string.h>

/* Filesystem operations are injected so the transaction can be tested on a host. */
typedef struct {
	void *context;
	/* Return 1 when present, 0 when absent, and -1 on any other error. */
	int (*probe) (void *context, const char *path);
	int (*read) (void *context, const char *path, uint8_t **data, size_t *length);
	int (*write) (void *context, const char *path, const uint8_t *data, size_t length);
	int (*rename) (void *context, const char *from, const char *to);
	int (*remove) (void *context, const char *path);
	void (*release) (void *context, uint8_t *data);
} InstallerFileOps;

static inline int installer_read_equals (const InstallerFileOps *ops, const char *path,
					 const uint8_t *expected, size_t expected_length)
{
	uint8_t *actual = NULL;
	size_t actual_length = 0;
	int ok = ops->read (ops->context, path, &actual, &actual_length) && actual
		 && actual_length == expected_length
		 && (expected_length == 0 || memcmp (actual, expected, expected_length) == 0);
	if (actual)
		ops->release (ops->context, actual);
	return ok;
}

static inline int installer_write_verified (const InstallerFileOps *ops, const char *path,
					    const uint8_t *data, size_t length)
{
	return ops->write (ops->context, path, data, length)
	       && installer_read_equals (ops, path, data, length);
}

/* Return 0 on failure, 1 on success, and 2 when success left a rollback file after cleanup failed. */
static inline int installer_replace (const InstallerFileOps *ops, const char *target,
				     const char *staged, const char *backup,
				     const uint8_t *old_data, size_t old_length,
				     const uint8_t *new_data, size_t new_length)
{
	char rollback[512];
	int target_state = ops->probe (ops->context, target);
	if (target_state != (old_data != NULL) || ops->probe (ops->context, staged) != 0)
		return 0;
	if (target_state) {
		if (!installer_read_equals (ops, target, old_data, old_length))
			return 0;
		int backup_state = ops->probe (ops->context, backup);
		if (backup_state < 0)
			return 0;
		if (backup_state ? !installer_read_equals (ops, backup, old_data, old_length)
				 : !installer_write_verified (ops, backup, old_data, old_length))
			return 0;
	}

	if (!installer_write_verified (ops, staged, new_data, new_length)) {
		int state = ops->probe (ops->context, staged);
		if (state == 1)
			(void) ops->remove (ops->context, staged);
		return 0;
	}

	if (target_state == 1) {
		if (snprintf (rollback, sizeof rollback, "%s.rollback", target) >= (int) sizeof rollback) {
			(void) ops->remove (ops->context, staged);
			return 0;
		}
		int rollback_state = ops->probe (ops->context, rollback);
		if (rollback_state != 0 || ops->rename (ops->context, target, rollback) != 0) {
			(void) ops->remove (ops->context, staged);
			return 0;
		}
		/* The file might have changed while we verified the backup and stage.
		 * Only the displaced file tells us which bytes we actually took away. */
		if (!installer_read_equals (ops, rollback, old_data, old_length)) {
			if (ops->probe (ops->context, target) == 0)
				ops->rename (ops->context, rollback, target);
			ops->remove (ops->context, staged);
			return 0;
		}
	}

	if (ops->probe (ops->context, target) != 0 || ops->rename (ops->context, staged, target) != 0) {
		/* A failed rename never gives us ownership of the destination. */
		if (target_state && ops->probe (ops->context, target) == 0)
			ops->rename (ops->context, rollback, target);
		ops->remove (ops->context, staged);
		return 0;
	}
	if (!installer_read_equals (ops, target, new_data, new_length)) {
		/* Keep unverified data for recovery. A read failure cannot tell us
		 * whether this is still our file. */
		if (ops->probe (ops->context, staged) == 0 && ops->rename (ops->context, target, staged) == 0
		    && target_state && ops->probe (ops->context, target) == 0)
			ops->rename (ops->context, rollback, target);
		return 0;
	}

	if (target_state == 1 && (!installer_read_equals (ops, rollback, old_data, old_length) || ops->remove (ops->context, rollback) != 0))
		return 2;
	return 1;
}

#endif
