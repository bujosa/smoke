
CREATE TABLE IF NOT EXISTS `orkalio:jobs` (
  `seq` BIGINT NOT NULL AUTO_INCREMENT,
  `id` VARCHAR(255) NOT NULL,
  `topic` VARCHAR(255) NOT NULL,
  `payload` LONGTEXT NOT NULL,
  `status` VARCHAR(32) NOT NULL DEFAULT 'pending',
  `attempts` INT NOT NULL DEFAULT 0,
  `max_attempts` INT NOT NULL DEFAULT 3,
  `owner` VARCHAR(255) NULL,
  `lease_until` DATETIME(3) NULL,
  PRIMARY KEY (`id`),
  UNIQUE KEY `uidx_orkalio_jobs_seq` (`seq`),
  KEY `idx_orkalio_jobs_ready` (`topic`, `status`, `lease_until`, `seq`)
) ENGINE=InnoDB DEFAULT CHARSET=utf8mb4 COLLATE=utf8mb4_unicode_ci;

CREATE TABLE IF NOT EXISTS `orkalio:queue_totals` (
  `id` INT PRIMARY KEY NOT NULL,
  `completed` BIGINT NOT NULL DEFAULT 0
) ENGINE=InnoDB DEFAULT CHARSET=utf8mb4 COLLATE=utf8mb4_unicode_ci;

INSERT IGNORE INTO `orkalio:queue_totals` (`id`, `completed`) VALUES (1, 0);
