"""Regression checks for the pinned consent page and transaction binding."""
from pathlib import Path
import sys
import unittest

sys.path.insert(0, str(Path(__file__).resolve().parents[2] / "deploy/local"))
from consent import CALLBACK, approval, login_grant

MAS = "https://mas.owned.siwk.test"
GRANT = "01J00000000000000000000001"
PAGE = MAS + "/consent/" + GRANT
FORM = f'''<form class="cpd-form-root" method="POST">
<input type="hidden" name="csrf" value="test-token">
<button type="submit" name="" value="">Continue</button></form>
<a href="{CALLBACK}?state=pending&amp;error=access_denied">Cancel</a>'''


class ConsentTests(unittest.TestCase):
    def test_initial_redirect(self):
        url = MAS + "/login?kind=continue_authorization_grant&id=" + GRANT
        self.assertEqual(login_grant(url, MAS), GRANT)
        for changed in (url.replace("mas.", "other."), url + "&id=" + GRANT, url + "&scope=extra",
                        url.replace("continue_authorization_grant", "other"), PAGE):
            with self.subTest(changed=changed), self.assertRaises(ValueError):
                login_grant(changed, MAS)

    def test_expected_consent(self):
        self.assertEqual(approval(FORM, PAGE, MAS, GRANT, "pending"), {"csrf": "test-token"})

    def test_different_transaction(self):
        for page in (PAGE[:-1]+"2", PAGE.replace("mas.", "other."), PAGE+"?client_id=other"):
            with self.subTest(page=page), self.assertRaises(ValueError):
                approval(FORM, page, MAS, GRANT, "pending")

    def test_changed_form(self):
        for change in (FORM.replace("pending","other"), FORM.replace(CALLBACK,CALLBACK+"/other"),
                       FORM.replace('method="POST"', 'method="GET"'),
                       FORM.replace('<form ', '<form action="https://other.invalid/" '),
                       FORM.replace('type="submit"', 'type="submit" formaction="/unrelated"'),
                       FORM.replace('name="csrf"','name="scope"'), FORM.replace('type="hidden"','type="text"'),
                       FORM.replace('<button','<input name="scope" value="extra"><button'),
                       FORM.replace('name="csrf"','name="csrf" name="scope"'), FORM + FORM):
            with self.subTest(change=change), self.assertRaises(ValueError):
                approval(change, PAGE, MAS, GRANT, "pending")


unittest.main()
