import { expect, test } from '@playwright/test';

import { startCompanySmokeHost } from '../../helpers/company.js';
import { BINARY_PROJECT, startCompanyBinaryHost } from '../../helpers/companyBinary.js';
/**
 * The whole Company path, driven the way a user drives it: type a prompt, answer
 * what it asks, read the Contract, approve it, and watch the work be verified.
 *
 * Every assertion is a visible outcome. Nothing here reads the fixture's
 * filesystem state — what the worker wrote is proven by the declared check
 * command passing and by the report naming the file it touched, both of which
 * the user can see in the drawer.
 */
test(
  'Company plans, asks, waits for approval, then verifies the approved work',
  {
    tag: '@area:company',
  },
  async ({ page }, testInfo) => {
    // A real chain — real host, PTY helper, bridge, and one OS process per role —
    // is minutes of work on a cold Windows box. 240s covers the full
    // Director→Advisor→approval→Worker→verify→Judge path plus the drawer proof.
    test.setTimeout(240_000);
    // The `binary` project boots the real board command; every other project the in-process host.
    const host =
      testInfo.project.name === BINARY_PROJECT
        ? await startCompanyBinaryHost()
        : await startCompanySmokeHost();
    try {
      // A run meant for Rust (rust.yml) must not pass on a board that Node serves.
      const expectedEngine = process.env.PIXEL_AGENTS_EXPECT_ENGINE;
      if ('engine' in host && expectedEngine !== undefined) {
        expect(host.engine).toBe(expectedEngine);
        console.log(`[e2e] board served by the ${host.engine} engine`);
      }
      await page.setViewportSize({ width: 1440, height: 1000 });
      await page.goto(host.url);

      const company = page.getByTestId('company-workspace');
      await expect(company).toBeVisible();
      // The catalog is only real once a native runtime has answered for it. Its
      // reading lives in the status pill's popover, so open it, read it, close it.
      const statusPill = company.locator('button[aria-controls="company-status-pill"]');
      await statusPill.click();
      const status = page.getByRole('dialog', { name: 'Trạng thái công ty' });
      await expect(status.getByText(/^\d+\/\d+ dùng được$/)).toBeVisible({
        timeout: 45_000,
      });
      await page.keyboard.press('Escape');
      await expect(status).toBeHidden();

      await page
        .getByTestId('prompt-input')
        .fill(
          'Create result.txt with the verification fixture content and run the declared verify.',
        );
      // Plain Enter types into the selected session's terminal; Ctrl+Shift+Enter hands
      // the prompt to the Company workflow, which starts new work with no session selected.
      await page.getByTestId('prompt-input').press('Control+Shift+Enter');

      // The Company asks before it plans; the question waits in the attention bar
      // and opens in the detail pane, where it takes a real answer.
      const attention = company.getByTestId('attention-bar');
      await attention.getByRole('button', { name: /Câu hỏi/ }).click({ timeout: 45_000 });
      const question = company.getByTestId('question-panel');
      await expect(question.getByText('Create the result file?', { exact: true })).toBeVisible();
      await question.getByRole('radio', { name: /proceed/i }).check();
      await question.getByRole('button', { name: 'Gửi câu trả lời' }).click();

      // Nothing runs until the Contract is approved, so the board stays empty of work.
      await attention.getByRole('button', { name: /Chờ duyệt/ }).click({ timeout: 45_000 });
      const plan = company.getByTestId('contract-plan');
      await expect(plan).toBeVisible();
      await expect(plan).toContainText('result.txt');
      // The plan names the file the approved task will write and the criterion it
      // will be held to; the command that proves it runs after approval.
      await expect(plan).toContainText('exists in the workspace');
      await expect(
        company.getByTestId('company-board').getByTestId('company-lane-done'),
      ).toContainText('Chưa có việc nào ở cột này.');

      const approve = plan.getByRole('button', { name: 'Duyệt và chạy' });
      await expect(approve).toBeEnabled({ timeout: 45_000 });
      await approve.click();

      // The Worker runs for real: it writes the file and reports the change.
      const done = company.getByTestId('company-lane-done');
      await expect(done.getByRole('button', { name: /result\.txt/ })).toBeVisible({
        timeout: 90_000,
      });

      await done.getByRole('button', { name: /result\.txt/ }).click();
      const drawer = company.getByTestId('session-drawer');
      // A task opens the drawer on its activity. The attempt's check sits under
      // Việc; the report sits under Chi tiết. The drawer itself is labelled Chi tiết,
      // so the tabs are read from the session's own tab strip.
      const tabs = drawer.getByRole('navigation', { name: 'Phần của phiên' });
      await tabs.getByRole('button', { name: 'Việc', exact: true }).click();
      // The declared check ran against the real workspace and exited zero.
      await expect(drawer).toContainText('mã thoát 0');

      await tabs.getByRole('button', { name: 'Chi tiết', exact: true }).click();
      // The report names the file that changed and says the requirement passed
      // (a satisfied requirement reads "Đã đạt").
      // The Judge writes the report after the task lands in Xong, so the panel can still read
      // "Chưa có báo cáo" for a moment; wait for it as long as for the task itself.
      const report = drawer.getByTestId('report-panel');
      await expect(report).toContainText('result.txt', { timeout: 90_000 });
      await expect(report).toContainText('Đã đạt');

      await page.screenshot({
        path: testInfo.outputPath('company-approved-result.png'),
        fullPage: true,
      });
    } finally {
      await testInfo.attach('company-host.log', { body: host.logs(), contentType: 'text/plain' });
      await host.close();
    }
  },
);
