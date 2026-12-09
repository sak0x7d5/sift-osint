cases.json: each case is a detection rule, a status code (null = no response) and a body, with the verdict sift_osint.detection.evaluate returns.
fingerprints.json: calibration.manifest_fingerprint of every adapted site, over these keys: url, urlProbe, urlProfile, request_method, request_payload, headers, strip_bad_char, regexCheck, detection, known, username_claimed.
Markers in the WMN manifest are plain substrings, not regexes.
