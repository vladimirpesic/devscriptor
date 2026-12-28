CREATE FUNCTION compute_total(count INTEGER) RETURNS INTEGER AS $$ -- [[function compute_total]]
    SELECT count + 1;
$$ LANGUAGE sql;

CREATE FUNCTION checkout(count INTEGER) RETURNS INTEGER AS $$ -- [[function checkout]]
    SELECT compute_total(count); -- [[calls compute_total]]
$$ LANGUAGE sql;
