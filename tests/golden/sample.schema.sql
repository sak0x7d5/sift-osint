-- sqlite_master of sample.sqlite, sorted by (type, name).

-- index sqlite_autoindex_people_1 on people: implicit, no SQL

-- index sqlite_autoindex_person_usernames_1 on person_usernames: implicit, no SQL

-- index sqlite_autoindex_person_usernames_2 on person_usernames: implicit, no SQL

-- index sqlite_autoindex_results_1 on results: implicit, no SQL

-- index sqlite_autoindex_site_calibration_1 on site_calibration: implicit, no SQL

-- index sqlite_autoindex_usernames_1 on usernames: implicit, no SQL

-- table people
CREATE TABLE people (
                id INTEGER PRIMARY KEY,
                name TEXT UNIQUE NOT NULL,
                created_at TIMESTAMP DEFAULT CURRENT_TIMESTAMP,
                profile_summary TEXT,
                profile_summary_input_hash TEXT,
                profile_summary_updated_at TIMESTAMP
            );

-- table person_usernames
CREATE TABLE person_usernames (
                person_id INTEGER NOT NULL,
                username_id INTEGER NOT NULL UNIQUE,
                linked_at TIMESTAMP DEFAULT CURRENT_TIMESTAMP,
                PRIMARY KEY (person_id, username_id),
                FOREIGN KEY (person_id) REFERENCES people(id) ON DELETE CASCADE,
                FOREIGN KEY (username_id) REFERENCES usernames(id) ON DELETE CASCADE
            );

-- table results
CREATE TABLE results (
                id INTEGER PRIMARY KEY,
                username_id INTEGER NOT NULL,
                site_name TEXT NOT NULL,
                site_url TEXT,
                status TEXT NOT NULL,
                status_code INTEGER,
                query_time_ms REAL,
                error_context TEXT,
                response_text TEXT,
                ai_extraction TEXT,
                ai_extraction_contract_hash TEXT,
                scanned_at TIMESTAMP DEFAULT CURRENT_TIMESTAMP, ai_extraction_model TEXT, ai_extraction_reasoning TEXT, confidence TEXT, transport TEXT,
                FOREIGN KEY (username_id) REFERENCES usernames(id),
                UNIQUE(username_id, site_name)
            );

-- table site_calibration
CREATE TABLE site_calibration (
                site_name TEXT PRIMARY KEY,
                tier TEXT NOT NULL,
                reason TEXT,
                detail TEXT,
                known_user TEXT,
                calibrated_at TIMESTAMP NOT NULL,
                manifest_fingerprint TEXT NOT NULL
            );

-- table usernames
CREATE TABLE usernames (
                id INTEGER PRIMARY KEY,
                username TEXT UNIQUE NOT NULL,
                profile_summary TEXT,
                profile_summary_input_hash TEXT,
                profile_summary_updated_at TIMESTAMP,
                last_scanned_at TIMESTAMP DEFAULT CURRENT_TIMESTAMP
            );
